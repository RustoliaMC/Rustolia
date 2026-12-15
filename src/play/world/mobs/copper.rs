//! CopperGolemAi and TransportItemsBetweenContainers. Navigation runs
//! with the ordinary mob goals. Tick the actual transport after publishing
//! movement so a failed cross-chunk move cannot repeat an item transfer.
use super::*;
use crate::mobs::CopperGolem;
use crate::player_data::Item;
use crate::registry::CollisionBox;
use std::sync::atomic::Ordering;

mod chest;
use chest::Target;

type Pos=[i32;3];
type Changes=HashMap<ChunkPos,(Arc<ChunkData>, Arc<ChunkData>)>;

fn key([x,_,z]:Pos)->ChunkPos{ChunkPos::new(x>>4,z>>4)}

fn near(mob:&Mob,positions:&[Pos],reach:f64)->bool{
    let body=mob.body(mob.pose.pos);
    positions.iter().any(|&p|{
        let [x,y,z]=p.map(f64::from);
        let inset=|axis:usize, offset:i32| if positions.iter().any(|q| q[axis]==p[axis]+offset){0.} else {0.0625};
        let range = CollisionBox{
            min:[x+inset(0,-1)-reach,y-0.5,z+inset(2,-1)-reach],
            max:[x+1.-inset(0,1)+reach,y+1.375,z+1.-inset(2,1)+reach],
        };
        range.intersects_entity(&body)
    })
}

fn visible_chest(sim:&Simulation, chunks:&Chunks, mob:&Mob, at:Pos) -> bool{
    let mut from = mob.pose.pos;
    from[1]+=mob.dimensions()[1]*0.5;
    crate::redstone::DIRECTIONS.into_iter().any(|side|{
        let end=std::array::from_fn(|i|f64::from(at[i])+0.5+f64::from(side[i])*0.5);
        crate::targeting::clip_path(&sim.registry,from,end,|p @ [x,y,z]|{
            let data=chunks.get(&key(p))?.chunk.read().unwrap();
            sim.registry.block_id(data.block(x,y,z)?)
        }).flatten().is_some_and(|hit| hit.pos==at)
    })
}

fn exchange(hand:&mut Option<Item>,slots:&mut [Option<Item>],registry:&RegistrySnapshot) -> io::Result<bool>{
    let Some(held)=hand.as_mut() else {
        for slot in slots {
            if let Some(stack)=slot {
                let mut take = stack.clone();
                take.count=take.count.min(16);
                stack.count -= take.count;
                *hand=Some(take);
                if stack.count==0 { *slot=None; }
                return Ok(true)
            }
        }
        return Ok(false)
    };
    // First empty slot wins even if a matching partial stack is later.
    let max=crate::drops::stack_limit(held,registry)?;
    let old=held.count;
    for slot in slots {
        let Some(stack)=slot else {
            *slot=hand.take();
            return Ok(true)
        };
        if stack.id==held.id && stack.components()==held.components() {
            let n = held.count.min(max.saturating_sub(stack.count));
            stack.count+=n;
            held.count-=n;
            if held.count==0{
                *hand=None;
                return Ok(true)
            }
        }
    }
    Ok(old!=held.count)
}

fn unreachable(copper:&mut CopperGolem,at:Pos){
    copper.visited.retain(|&p|p!=at);
    copper.unreachable.push(at);
    copper.expires=6000;
    copper.stop();
    if copper.unreachable.len()>50{
        copper.reset_search();
        copper.cooldown=140;
    }
}

impl Simulation {
    pub(super) fn copper_sort(
        &self, chunks:&mut Chunks, ground:&ground::Ground, live:&TickWorld,
        chunk:ChunkPos,id:i32,
    )->io::Result<()>{
        if !live.owns(chunk){return Ok(())}
        let Some(world)=self.gateway_world.get().and_then(Weak::upgrade) else { return Ok(()) };
        let Some(source)=self.state.lock().unwrap().by_chunk.get(&chunk).cloned() else {return Ok(())};
        let Some(index)=source.iter().position(|m|m.id==id && m.health>0.) else {return Ok(())};
        let mob=&source[index];
        let Some(mut copper)=mob.copper.clone() else {return Ok(())};
        let mut changes=Changes::new();
        let mut signals=Vec::new();
        self.transport(chunks,&world,mob,&mut copper,&mut changes,&mut signals)?;
        let opened=mob.copper.as_ref().unwrap().lids.is_none() && copper.lids.is_some();
        let stopped = copper.action!=0 || copper.waiting;
        let arrived = mob.copper.as_ref().unwrap().target.is_some() && copper.target.is_none();
        // Both callback sites run on immutable, unconsumed snapshots. Fold
        // the final hand and all changed halves under one checkpoint fence.
        {
            let _save=self.rewards.read().unwrap();
            if changes.iter().any(|(key,(before,_))|
                chunks.get(key).is_none_or(|c| c.writing.strong_count()!=0 || !Arc::ptr_eq(&c.chunk.read().unwrap(),before))
            ){return Ok(())}
            let mut state=self.state.lock().unwrap();
            let Some(group)=state.by_chunk.get_mut(&chunk) else {return Ok(())};
            if !Arc::ptr_eq(&source,group){return Ok(())}
            drop(source);
            let mob=&mut Arc::make_mut(group)[index];
            mob.copper=Some(copper);
            if stopped || arrived {
                mob.brain.path.clear();
                mob.brain.target=None;
            }
            if stopped {
                mob.pose.motion[0]=0.;
                mob.pose.motion[2]=0.;
            }
            for (key,(_,next)) in changes {
                let loaded=chunks.get_mut(&key).unwrap();
                *loaded.chunk.write().unwrap()=next;
                self.dirty.mark(key,loaded);
            }
        }
        for pos in &signals{chunks.get_mut(&key(*pos)).unwrap().container_changed(*pos);}
        if (opened || !signals.is_empty()) && let Some(circuit)=self.circuit.upgrade()
            && let Some(power)=circuit.get(){
            power.flush_container_changes(chunks,ground)?;
        }
        Ok(())
    }

    fn transport(
        &self, chunks:&mut Chunks, world:&World, mob:&Mob,copper:&mut CopperGolem,
        changes:&mut Changes,signals:&mut Vec<Pos>,
    )->io::Result<()>{
        if mob.no_ai || mob.leash.is_some() || mob.brain.panic>0 || mob.hurt_ticks>0
            || mob.protectors.as_ref().is_some_and(|p|p[0].is_some()) {
            copper.stop();
            return Ok(())
        }
        if copper.cooldown>0 {
            copper.cooldown-=1;
            if copper.cooldown>0{return Ok(())}
        }
        if copper.expires>0 {
            copper.expires-=1;
            if copper.expires==0 {
                copper.visited.clear();
                copper.unreachable.clear();
            }
        }
        let Some(target)=copper.target.and_then(|pos|Target::resolve(chunks,world,mob,pos)) else {
            copper.stop();
            if copper.visited.len()<10 && let Some(next)=Target::select(self,chunks,world,mob,copper) {
                copper.target=Some(next.pos);
                copper.visited.push(next.pos);
                copper.expires=6000;
            } else {
                copper.reset_search();
                copper.cooldown=140;
            }
            return Ok(())
        };
        let positions=target.positions();
        if let Some(lids)=&copper.lids {
            if !near(mob,&positions,2.) || lids.len()!=positions.len() || lids.iter().any(|l|l.load(Ordering::Acquire)){
                copper.stop();
                return Ok(())
            }
        } else {
            copper.waiting=near(mob,&positions,3.) && positions.iter().any(|&p|openers::has_viewers(chunks,p));
            if copper.waiting{return Ok(())}
            let done=mob.brain.path.is_empty() && copper.travel>0;
            let reached=near(mob,&positions,if done {1.} else {0.5});
            if !reached || !visible_chest(self,chunks,mob,target.pos) {
                copper.travel+=1;
                if (done && copper.travel>3) || copper.travel>600 {
                    unreachable(copper,target.pos);
                }
                return Ok(())
            }
            let Some(slots)=target.read(self,chunks,world) else {copper.stop();return Ok(())};
            let accepted=target.accepts(self,chunks,mob,&slots);
            copper.action=match (copper.held.is_some(),accepted) {
                (false,true)=>1,(false,false)=>2,(true,true)=>3,(true,false)=>4,
            };
            copper.lids=Some(openers::open_for_golem(chunks,&self.registry,&positions)?);
        }
        copper.progress+=1;
        if copper.progress==9 && !mob.silent {
            let sound=match copper.action {
                1=>"minecraft:entity.copper_golem.no_item_get",
                2=>"minecraft:entity.copper_golem.no_item_no_get",
                3=>"minecraft:entity.copper_golem.item_drop",
                _=>"minecraft:entity.copper_golem.item_no_drop",
            };
            self.play_sound(sound,6,mob.pose.pos,1.,1.);
        }
        if copper.progress>=60 {
            copper.stop();
            let Some(mut slots)=target.read(self,chunks,world) else {return Ok(())};
            let before:Changes=positions.iter().map(|&p| {
                let source=chunks[&key(p)].chunk.read().unwrap().clone();
                (key(p),(source.clone(),source))
            }).collect();
            if target.accepts(self,chunks,mob,&slots) {
                let pickup=copper.held.is_none();
                if exchange(&mut copper.held,&mut slots,&self.registry)? {
                    *changes=before;
                    target.stage(self,&slots,changes)?;
                    *signals=positions;
                    if pickup || copper.held.is_none(){copper.reset_search()}
                }
            }
        }
        Ok(())
    }
}
