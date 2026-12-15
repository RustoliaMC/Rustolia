use super::*;

/// A cell has only one final writer. In particular, a push can replace a
/// popped block and the old location of a moved block in the same line.
struct Edit {
    pos: Pos,
    state: BlockState,
    entity: Option<MovingPiston>,
}

impl Edit {
    fn plain(pos: Pos, state: BlockState) -> Self {
        Self {
            pos,
            state,
            entity: None,
        }
    }
    fn moving(
        pos: Pos,
        facing: usize,
        sticky: bool,
        source: bool,
        extending: bool,
        state: BlockState,
    ) -> Self {
        Self {
            pos,
            state: piston::moving(sticky, facing, piston::MOVING),
            entity: Some(MovingPiston {
                state,
                facing,
                extending,
                source,
                progress: 0.,
            }),
        }
    }
}

pub(super) struct Move {
    pub event: Event,
    pub facing: usize,
    pub sticky: bool,
    pub finish: Option<BlockState>,
    pub plan: Plan,
    pub partners: Vec<(Pos, BlockState)>,
}

impl Move {
    pub(super) fn commit(
        self,
        power: &Simulation,
        chunks: &mut Chunks,
        ctx: &Context<'_>,
        mut staged: HashMap<ChunkPos, Arc<ChunkData>>,
    ) -> io::Result<()> {
        let Move {
            event: Event {
                pos, id, action, ..
            },
            facing,
            sticky,
            finish,
            plan,
            partners,
        } = self;
        let extending = action == 0;
        let movement = facing ^ usize::from(!extending);
        let front = offset(pos, facing);
        let two = offset(front, facing);
        let mut edits = Vec::with_capacity(plan.moved.len() * 2 + plan.broken.len() + 3);
        let air = || BlockState::new("minecraft:air");
        let body = piston::body(sticky, facing, extending);
        if !extending {
            edits.push(Edit::moving(pos, facing, sticky, true, false, body.clone()));
            if let Some(state) = finish {
                edits.push(Edit::plain(two, state));
            }
        }
        // All source reads precede the first edit, including sticky
        // branches which feed back into an already visited line.
        for &from in plan.moved.iter().rev() {
            let Some(before) = power.read(chunks, from) else {
                return Ok(());
            };
            let to = offset(from, movement);
            if edits.iter().any(|e| e.pos == to) {
                return Ok(());
            }
            edits.push(Edit::moving(
                to,
                facing,
                false,
                false,
                extending,
                power.state(before),
            ));
        }
        if extending {
            if edits.iter().any(|e| e.pos == front) {
                return Ok(());
            }
            edits.push(Edit::moving(
                front,
                facing,
                sticky,
                true,
                true,
                piston::head(sticky, facing, false),
            ));
        } else if !edits.iter().any(|e| e.pos == front) {
            edits.push(Edit::plain(front, air()));
        }
        for &from in &plan.moved {
            if !edits.iter().any(|e| e.pos == from) {
                edits.push(Edit::plain(from, air()));
            }
        }
        if extending {
            edits.push(Edit::plain(pos, body));
        }
        let registry = &power.registry;
        let mut rewards = breakage::Broken::default();
        let mut broken = Vec::new();
        let mut seen = HashSet::new();
        for &at in plan.broken.iter().rev() {
            if !seen.insert(at) {
                return Ok(());
            }
            let Some(before) = power.read(chunks, at) else {
                return Ok(());
            };
            let state = power.state(before);
            match rewards.stage(ctx, chunks, &mut staged, pos, at, &state) {
                Ok(true) => (),
                Ok(false) => return Ok(()),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                    ) =>
                {
                    return Ok(());
                }
                Err(error) => return Err(error),
            }
            broken.push((at, before));
            if !edits.iter().any(|e| e.pos == at) {
                edits.push(Edit::plain(at, air()));
            }
        }
        let direct = broken.len();
        for (at, replacement) in partners {
            if edits.iter().any(|e| e.pos == at) {
                return Ok(());
            }
            let Some(before) = power.read(chunks, at) else {
                return Ok(());
            };
            rewards.shape_drop(ctx, chunks, at, &power.state(before))?;
            broken.push((at, before));
            edits.push(Edit::plain(at, replacement));
        }
        let mut updates = Vec::with_capacity(edits.len());
        for edit in edits {
            let at = edit.pos;
            let [x, y, z] = at;
            let data = Arc::make_mut(staged.get_mut(&chunk(at)).unwrap());
            let Some(old) = data.block(x, y, z) else {
                return Ok(());
            };
            if *old.name() == piston::MOVING {
                if data.remove_moving_piston(at, registry).is_err() {
                    return Ok(());
                }
            } else if !matches!(data.find_block_entity_id(at, "minecraft:piston"), Ok(None)) {
                return Ok(());
            }
            let Some(before) = power.read(chunks, at) else {
                return Ok(());
            };
            let old = data
                .set_block(x, y, z, edit.state.clone())
                .map_err(io::Error::other)?;
            if let Some(p) = &edit.entity
                && data.set_moving_piston(at, p, registry).is_err()
            {
                return Ok(());
            }
            updates.push((edit, old, before, data.block_revision()));
        }
        let drops = match rewards.finish(ctx, chunks) {
            Ok(Some(drops)) => drops,
            Ok(None) => return Ok(()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                ) =>
            {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        // All block entities and ground reservations are ready to publish.
        for (key, data) in staged {
            let loaded = chunks.get_mut(&key).unwrap();
            loaded.replace(data);
            power.dirty.mark(key, loaded);
        }
        let name = &registry.block_state(id).unwrap().name;
        chunks[&chunk(pos)]
            .effects
            .piston(registry, pos, name, action, facing);
        let mut publication = watchers::Publication::new(updates.len());
        for (edit, old, _, revision) in &mut updates {
            let loaded = chunks.get_mut(&chunk(edit.pos)).unwrap();
            if let Some(q) = &mut loaded.circuit.pistons {
                q.moving.retain(|m| m.pos != edit.pos);
            }
            if let Some(p) = edit.entity.take() {
                moving(
                    loaded,
                    edit.pos,
                    p,
                    registry,
                    power.next_tick_order.fetch_add(1, Ordering::Relaxed),
                );
            }
            publication.push(loaded, edit.pos, old, &edit.state, false, *revision);
            loaded.container_shape_changed(edit.pos);
        }
        publication.finish();
        ctx.ground.publish(drops);
        let mut actions = Vec::new();
        if !extending {
            actions.push(Action::PistonNotify(pos, power.read(chunks, pos).unwrap()));
            actions.push(Action::Shape(pos));
        }
        for (edit, ..) in &updates {
            if edit.pos != pos {
                actions.push(Action::Shape(edit.pos));
            }
        }
        for (index, (at, old)) in broken.into_iter().enumerate() {
            if index >= direct {
                chunks[&chunk(at)].effects.level_event_data(at, 2001, old);
            }
            power.piston_break_event(chunks, ctx.sim, at, &power.state(old));
            actions.push(Action::Changed(at, Some(old)));
        }
        for &from in plan.moved.iter().rev() {
            if let Some((_, _, before, _)) = updates.iter().find(|(e, ..)| e.pos == from) {
                actions.push(Action::PistonNotify(from, *before));
            }
        }
        if extending {
            let head = registry
                .block_id(&piston::head(sticky, facing, false))
                .unwrap();
            actions.push(Action::PistonNotify(front, head));
            actions.push(Action::Changed(pos, Some(id)));
        } else if plan.moved.is_empty() {
            actions.push(Action::PistonNotify(
                front,
                registry.default_block_state(piston::HEAD).unwrap(),
            ));
        }
        power.apply(chunks, ctx.ground, &actions, None)?;
        let event = if extending {
            "minecraft:block_activate"
        } else {
            "minecraft:block_deactivate"
        };
        power.game_event(chunks, pos.map(|v| f64::from(v) + 0.5), event, None);
        let liquid = power.liquid.upgrade();
        for (edit, _, before, _) in updates {
            power.support_loss(chunks, ctx.ground, edit.pos, before)?;
            if let Some(flow) = liquid.as_ref().and_then(|holder| holder.get()) {
                flow.notify(chunks, ctx.ground, edit.pos)?;
            }
        }
        Ok(())
    }
}
