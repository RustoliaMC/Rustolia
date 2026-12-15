//! Vehicle ride geometry and minecart specializations.

pub mod minecart;

pub mod boat {
    //! Rafts share the boat and chest-boat lifecycle and override ride height.

    #[derive(Clone, Debug, PartialEq)]
    pub struct Raft<Item> {
        pub drop_item: Item,
    }

    impl<Item> Raft<Item> {
        pub fn ride_height(height: f32) -> f64 {
            f64::from(height * 0.8888889_f32)
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct ChestRaft<Item, Container> {
        pub drop_item: Item,
        pub container: Container,
    }

    impl<Item, Container> ChestRaft<Item, Container> {
        pub fn ride_height(height: f32) -> f64 {
            Raft::<Item>::ride_height(height)
        }
    }
}
