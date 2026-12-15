//! Each criterion is cancellable. Completion notifies listeners before
//! rewards, and can replace or suppress the eventual announcement.
use super::*;

impl Player {
    fn advancement_event(
        &self,
        session: &mut Session<'_>,
        key: &str,
        criterion: Option<&str>,
    ) -> io::Result<AdvancementDecision> {
        let Some(provider) = session.advancement_events.cloned() else {
            return Ok(AdvancementDecision::Default);
        };
        if session.player_details {
            session.slot.refresh_details(self.details());
        }
        let id = session.slot.id;
        let key = key.to_owned();
        let name = criterion.map(str::to_owned);
        session.slot.on_owner(&session.world.live, move || {
            provider(id, &key, name.as_deref())
        })
    }

    pub(super) fn advancement_criterion(
        &self,
        session: &mut Session<'_>,
        key: &str,
        criterion: &str,
    ) -> io::Result<bool> {
        Ok(!matches!(
            self.advancement_event(session, key, Some(criterion))?,
            AdvancementDecision::Cancel
        ))
    }

    pub(super) fn advancement_done(
        &self,
        session: &mut Session<'_>,
        key: &str,
        announce: bool,
    ) -> io::Result<bool> {
        self.advancement_message.set(None);
        Ok(match self.advancement_event(session, key, None)? {
            AdvancementDecision::Default => announce,
            AdvancementDecision::Cancel => false,
            AdvancementDecision::Message(bytes) => {
                self.advancement_message.set(Some(bytes));
                true
            }
        })
    }

    pub(super) fn take_advancement_message(&self) -> Option<Vec<u8>> {
        self.advancement_message.take()
    }
}
