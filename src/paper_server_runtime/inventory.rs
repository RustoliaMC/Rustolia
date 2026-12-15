use super::{Key, entity::EntityHandle, util::BlockPos};

pub trait ContainerHost {
    type Handle: Copy;
    type Item;
    type World;
    fn size(&self, container: Self::Handle) -> usize;
    fn is_empty(&self, container: Self::Handle) -> bool;
    fn item(&self, container: Self::Handle, slot: usize) -> Option<&Self::Item>;
    fn remove(
        &mut self,
        container: Self::Handle,
        slot: usize,
        amount: Option<u32>,
    ) -> Option<Self::Item>;
    fn set(&mut self, container: Self::Handle, slot: usize, item: Self::Item);
    fn max_stack(&self, container: Self::Handle) -> u32;
    fn set_max_stack(&mut self, container: Self::Handle, count: u32);
    fn set_changed(&mut self, container: Self::Handle);
    fn is_valid(&self, container: Self::Handle, player: EntityHandle) -> bool;
    fn contents(&self, container: Self::Handle) -> &[Self::Item];
    fn on_open(&mut self, container: Self::Handle, player: EntityHandle);
    fn on_close(&mut self, container: Self::Handle, player: EntityHandle);
    fn viewers(&self, container: Self::Handle) -> &[EntityHandle];
    fn location(&self, container: Self::Handle) -> Option<(Self::World, BlockPos)>;
    fn clear(&mut self, container: Self::Handle);
}

pub struct PaperInventoryCustomHolderContainer<H, O, C> {
    pub handle: H,
    pub owner: O,
    pub inventory_type: Key,
    pub title: C,
    pub legacy_title: String,
}

impl<H: Copy, O, C> PaperInventoryCustomHolderContainer<H, O, C> {
    pub fn new(
        handle: H,
        owner: O,
        inventory_type: Key,
        custom_title: Option<C>,
        default_title: C,
        serialize: impl FnOnce(&C) -> String,
    ) -> Self {
        let title = custom_title.unwrap_or(default_title);
        let legacy_title = serialize(&title);
        Self {
            handle,
            owner,
            inventory_type,
            title,
            legacy_title,
        }
    }

    pub fn item<'a, S: ContainerHost<Handle = H>>(
        &self,
        host: &'a S,
        slot: usize,
    ) -> Option<&'a S::Item> {
        host.item(self.handle, slot)
    }
}

impl<H: Copy, O, C> PaperInventoryCustomHolderContainer<H, O, C> {
    pub fn size(&self, host: &impl ContainerHost<Handle = H>) -> usize {
        host.size(self.handle)
    }

    pub fn is_empty(&self, host: &impl ContainerHost<Handle = H>) -> bool {
        host.is_empty(self.handle)
    }

    pub fn remove<S: ContainerHost<Handle = H>>(
        &self,
        host: &mut S,
        slot: usize,
        amount: u32,
    ) -> Option<S::Item> {
        host.remove(self.handle, slot, Some(amount))
    }

    pub fn remove_no_update<S: ContainerHost<Handle = H>>(
        &self,
        host: &mut S,
        slot: usize,
    ) -> Option<S::Item> {
        host.remove(self.handle, slot, None)
    }

    pub fn set<S: ContainerHost<Handle = H>>(&self, host: &mut S, slot: usize, item: S::Item) {
        host.set(self.handle, slot, item);
    }

    pub fn max_stack(&self, host: &impl ContainerHost<Handle = H>) -> u32 {
        host.max_stack(self.handle)
    }

    pub fn set_max_stack(&self, host: &mut impl ContainerHost<Handle = H>, count: u32) {
        host.set_max_stack(self.handle, count);
    }

    pub fn changed(&self, host: &mut impl ContainerHost<Handle = H>) {
        host.set_changed(self.handle);
    }

    pub fn is_valid(&self, host: &impl ContainerHost<Handle = H>, player: EntityHandle) -> bool {
        host.is_valid(self.handle, player)
    }

    pub fn contents<'a, S: ContainerHost<Handle = H>>(&self, host: &'a S) -> &'a [S::Item] {
        host.contents(self.handle)
    }

    pub fn open(&self, host: &mut impl ContainerHost<Handle = H>, player: EntityHandle) {
        host.on_open(self.handle, player);
    }

    pub fn close(&self, host: &mut impl ContainerHost<Handle = H>, player: EntityHandle) {
        host.on_close(self.handle, player);
    }

    pub fn viewers<'a>(&self, host: &'a impl ContainerHost<Handle = H>) -> &'a [EntityHandle] {
        host.viewers(self.handle)
    }

    pub fn location<S: ContainerHost<Handle = H>>(&self, host: &S) -> Option<(S::World, BlockPos)> {
        host.location(self.handle)
    }

    pub fn clear(&self, host: &mut impl ContainerHost<Handle = H>) {
        host.clear(self.handle);
    }
}
