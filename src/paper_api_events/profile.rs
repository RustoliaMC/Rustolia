//! Profile resolution and whitelist events.
use std::collections::BTreeSet;

use super::*;

payload! { FillProfileEvent { profile: PlayerProfile => set_profile } }
payload! { LookupProfileEvent { profile: PlayerProfile => set_profile } }
payload! { PreFillProfileEvent { profile: PlayerProfile => set_profile } }

impl PreFillProfileEvent {
    pub fn set_properties(&self, properties: impl IntoIterator<Item = ProfileProperty>) {
        let properties = properties.into_iter().collect();
        self.profile.borrow_mut().properties = properties;
    }
}

payload! { PreLookupProfileEvent { name: String } defaults {
    uuid: Option<Uuid> => set_uuid = None,
    profile_properties: BTreeSet<ProfileProperty> => set_profile_properties = BTreeSet::new(),
} }

impl PreLookupProfileEvent {
    pub fn add_profile_properties(&self, properties: impl IntoIterator<Item = ProfileProperty>) {
        let properties: Vec<_> = properties.into_iter().collect();
        self.profile_properties.borrow_mut().extend(properties);
    }
}

payload! { ProfileWhitelistVerifyEvent {
    profile: PlayerProfile, whitelist_enabled: bool, is_op: bool,
    whitelisted: bool => set_whitelisted, kick_message: Option<Component> => set_kick_message,
} }
