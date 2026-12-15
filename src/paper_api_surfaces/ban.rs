use std::marker::PhantomData;
use std::net::IpAddr;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanEntry<T> {
    pub target: T,
    pub created: SystemTime,
    pub expires: Option<SystemTime>,
    pub reason: String,
    pub source: String,
}

pub trait BanList {
    type Target;
    fn entry(&self, target: &Self::Target) -> Option<BanEntry<Self::Target>>;
    fn entries(&self) -> Vec<BanEntry<Self::Target>>;
    fn add(&mut self, entry: BanEntry<Self::Target>);
    fn pardon(&mut self, target: &Self::Target);
}

pub enum IpBanList {}
pub enum ProfileBanList {}

/// Typed ban-list token. The two constants correspond to Paper's IP and profile lists.
pub struct BanListType<T>(PhantomData<fn() -> T>);

impl BanListType<IpBanList> {
    pub const IP: Self = Self(PhantomData);
}
impl BanListType<ProfileBanList> {
    pub const PROFILE: Self = Self(PhantomData);
}

pub trait BanLists {
    type Profile;
    type IpList: BanList<Target = IpAddr>;
    type ProfileList: BanList<Target = Self::Profile>;
    fn ip_bans(&mut self, kind: BanListType<IpBanList>) -> &mut Self::IpList;
    fn profile_bans(&mut self, kind: BanListType<ProfileBanList>) -> &mut Self::ProfileList;
}
