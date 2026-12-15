//! The connection holds the live editor token. The region owner checks it
//! against the same sign when the asynchronous update arrives.
use super::{ChunkPos, Player, PlayerControl, Session};
use crate::protocol::sign;
use std::io;

impl Player {
    pub(super) fn open_sign_editor(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        front: bool,
    ) -> io::Result<()> {
        self.sign_editor = None;
        let Some(editor) = session
            .world
            .reserve_sign(&session.view, pos, front, session.slot)?
        else {
            return Ok(());
        };
        session
            .conn
            .send(sign::OPEN_EDITOR, &sign::open_editor(pos, front))?;
        self.sign_editor = Some(editor);
        Ok(())
    }

    pub(super) fn poll_sign_editor(&mut self) {
        if let Some(editor) = &self.sign_editor
            && (self.waiting
                || self.dead()
                || self.sleeping_pos().is_some()
                || !self.abilities.mode.may_build()
                || !self.within_range(editor.pos, 4.))
        {
            self.sign_editor = None;
        }
    }

    pub(super) fn update_sign(&mut self, session: &mut Session<'_>, data: &[u8]) -> io::Result<()> {
        let sign::Update { pos, front, lines } = sign::read(data)?;
        let [x, _, z] = pos;
        // Neither an unsolicited edit nor the correction path should
        // generate or acquire a chunk for the sender.
        if session.view.chunk(ChunkPos::new(x >> 4, z >> 4)).is_none() {
            return Ok(());
        }
        // Paper also exposes updates targeting a client-side sign, before
        // inspecting the real block. A veto keeps the current editor open.
        if session.controls.is_some()
            && session
                .control(PlayerControl::UncheckedSignChange {
                    pos,
                    front,
                    lines: lines.clone(),
                })?
                .cancelled
        {
            return Ok(());
        }
        let editor = self
            .sign_editor
            .take_if(|e| e.pos == pos && e.front == front);
        if let Some(editor) = editor
            && session.world.edit_sign(
                &session.view,
                editor,
                session.slot,
                lines,
                session.filter_text,
            )?
        {
            return Ok(());
        }
        // SignBlockEntity.updateSignText only corrects the client near
        // the block's integer corner. Missing signs have nothing to resend.
        let squared = self
            .pose
            .pos
            .into_iter()
            .zip(pos)
            .map(|(v, b)| (v - f64::from(b)).powi(2))
            .sum::<f64>();
        if squared < 32. * 32.
            && let Some((kind, current)) = session.world.sign_in_view(&session.view, pos)
        {
            let body = sign::block_entity_for(session.registry, pos, &current, kind)?;
            session.conn.send(sign::BLOCK_ENTITY_DATA, &body)?;
        }
        Ok(())
    }
}
