//! ServerboundEditBookPacket is validated before it can replace a stack.
//! The default text filter passes through each string as literal text.
use super::*;
use crate::books::{RichWritten, Text, Writable};
use crate::consumption::Hand;
use crate::protocol::read_string;

pub(super) const EDIT_BOOK: u32 = 24;
const OPEN_BOOK: u32 = 59;

struct Edit<'a> {
    slot: usize,
    pages: Vec<&'a str>,
    title: Option<&'a str>,
}

impl<'a> Edit<'a> {
    fn decode(mut data: &'a [u8]) -> io::Result<Self> {
        let slot = varint(&mut data, 5)? as usize;
        let count = varint(&mut data, 5)?;
        if count > 100 {
            return Err(invalid("too many book pages"));
        }
        let pages = (0..count)
            .map(|_| read_string(&mut data, 1024))
            .collect::<io::Result<Vec<_>>>()?;
        let [signed] = read(&mut data)?;
        let title = (signed != 0)
            .then(|| read_string(&mut data, 32))
            .transpose()?;
        end(data)?;
        Ok(Self { slot, pages, title })
    }

    // Paper's default item-validation.book-size counts UTF-8 bytes,
    // but uses Java string lengths and truncates the quota after each page.
    fn within_quota(&self) -> bool {
        let mut allowed = 2560_i64;
        let mut total = 0;
        for page in &self.pages {
            let units = page.encode_utf16().count();
            let fraction = (units as f64 / 255.).clamp(0.1, 1.);
            allowed = (allowed as f64 + 2560. * fraction * 0.98) as i64;
            if page.len() != units {
                let wide = page.encode_utf16().filter(|&c| c > 127).count();
                if wide > 1 {
                    allowed -= wide as i64;
                }
            }
            total += page.len() as i64;
        }
        total <= allowed
    }
}

impl Player {
    pub(super) fn edit_book(
        &mut self,
        session: &mut Session<'_>,
        data: &[u8],
    ) -> Result<(), SessionError> {
        let edit = Edit::decode(data)?;
        let now = Instant::now();
        if session
            .last_book_edit
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(1))
        {
            session
                .packet_diagnostics
                .rejected(PacketOutcome::Resync, "book edited too quickly");
            let slot = if matches!(edit.slot, 0..=8 | 40) {
                edit.slot
            } else {
                self.selected
            };
            self.force_held_slot(session, slot)?;
            return Ok(());
        }
        if !edit.within_quota() {
            let reason = "Book too large!";
            let message = crate::nbt::write_network(&crate::nbt::Tag::String(reason.into()))
                .map_err(io::Error::other)?;
            session.conn.send(32, &message)?;
            session.conn.flush_packets()?;
            return Err(SessionError::Disconnect(reason.into()));
        }
        session.last_book_edit = Some(now);
        if !matches!(edit.slot, 0..=8 | 40) {
            return Ok(());
        }
        let Some(item) = self.inventory[edit.slot].as_ref() else {
            return Ok(());
        };
        if item.id != "minecraft:writable_book" || item.writable_book().is_none() {
            return Ok(());
        }
        let mut proposal = item.clone();
        if let Some(title) = edit.title {
            proposal.set_written_book(&RichWritten {
                title: Text::plain(title),
                author: session.slot.name.clone(),
                generation: 0,
                pages: edit.pages.into_iter().map(Text::plain).collect(),
                resolved: true,
            })?;
        } else {
            proposal.set_writable_book(&Writable {
                pages: edit.pages.into_iter().map(Text::plain).collect(),
            })?;
        }
        // The listener sees the untouched inventory and may switch the
        // signing flag. Commit one complete stack only after its decision.
        if session.controls.is_some() {
            let response = self.life_event(
                session,
                PlayerControl::EditBook {
                    slot: edit.slot as u8,
                    books: Box::new([item.clone(), proposal.clone()]),
                },
            )?;
            match (response.cancelled, response.life) {
                (false, None) => {}
                (false, Some(LifeChange::Replace(Some(book))))
                    if book.count == item.count
                        && (book.written_book().is_some() || book.writable_book().is_some())
                        && crate::menu::metadata(session.registry, &book).is_ok() =>
                {
                    proposal = book;
                }
                _ => {
                    self.force_held_slot(session, edit.slot)?;
                    return Ok(());
                }
            }
        }
        self.inventory[edit.slot] = Some(proposal);
        self.force_held_slot(session, edit.slot)?;
        session.refresh(self)?;
        Ok(())
    }

    pub(super) fn open_book(
        &mut self,
        session: &mut Session<'_>,
        hand: Hand,
        slot: usize,
    ) -> io::Result<bool> {
        let Some(item) = &self.inventory[slot] else {
            return Ok(false);
        };
        if matches!(
            item.id.as_str(),
            Item::KNOWLEDGE_BOOK | "minecraft:written_book" | "minecraft:writable_book"
        ) && crate::menu::metadata(session.registry, item).is_err()
        {
            self.force_held_slot(session, slot)?;
            return Ok(true);
        }
        if item.id == Item::KNOWLEDGE_BOOK {
            let Some(keys) = item.recipe_keys() else {
                self.force_held_slot(session, slot)?;
                return Ok(true);
            };
            if self.recipe_book.is_none() || session.registry.entries("minecraft:recipe").is_none()
            {
                self.force_held_slot(session, slot)?;
                return Ok(true);
            }
            let original = item.clone();
            // KnowledgeBookItem.use consumes even an empty or unknown book.
            // It resolves every key before granting the first discovery.
            if self.abilities.mode != GameMode::Creative {
                self.inventory[slot] = None;
            }
            if !keys.is_empty()
                && keys
                    .iter()
                    .all(|key| session.registry.id("minecraft:recipe", key).is_some())
            {
                self.award_recipes(session, keys.iter().map(String::as_str))?;
                self.stats
                    .increment(session, statistics::USED, &original.id, 1);
                self.complete_item_action(session, slot, &original, None)?;
                self.swing_interaction(session, slot == 40, true)?;
            }
            self.sync_inventory_hand(session, slot, false)?;
            session.refresh(self)?;
            return Ok(true);
        } else if item.id == "minecraft:written_book" {
            if item.written_book().is_some() {
                session.conn.send(OPEN_BOOK, &[(hand == Hand::Off) as u8])?;
            }
        } else if item.id != "minecraft:writable_book" {
            return Ok(false);
        }
        // The writable-book editor is opened locally.
        let original = item.clone();
        self.stats
            .increment(session, statistics::USED, &original.id, 1);
        self.complete_item_action(session, slot, &original, None)?;
        Ok(true)
    }
}
