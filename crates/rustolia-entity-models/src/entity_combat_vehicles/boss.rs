//! Boss entity package.

pub mod enderdragon {
    //! Ender Dragon flight samples and phase namespace.
    use super::super::math::rot_lerp;

    pub mod phases {
        //! Ender Dragon phase package.
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Sample {
        pub y: f64,
        pub y_rot: f32,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct DragonFlightHistory {
        samples: [Sample; Self::LENGTH],
        head: Option<usize>,
    }

    impl Default for DragonFlightHistory {
        fn default() -> Self {
            Self {
                samples: [Sample::default(); Self::LENGTH],
                head: None,
            }
        }
    }

    impl DragonFlightHistory {
        pub const LENGTH: usize = 64;
        const MASK: usize = Self::LENGTH - 1;

        pub fn copy_from(&mut self, history: &Self) {
            self.clone_from(history);
        }

        pub fn record(&mut self, y: f64, y_rot: f32) {
            let sample = Sample { y, y_rot };
            let head = match self.head {
                Some(head) => (head + 1) & Self::MASK,
                None => {
                    self.samples.fill(sample);
                    0
                }
            };
            self.head = Some(head);
            self.samples[head] = sample;
        }

        pub fn get(&self, delay: i32) -> Sample {
            let head = self.head.unwrap_or(Self::MASK);
            self.samples[head.wrapping_sub(delay as usize) & Self::MASK]
        }

        pub fn interpolated(&self, delay: i32, partial_ticks: f32) -> Sample {
            let current = self.get(delay);
            let previous = self.get(delay.wrapping_add(1));
            Sample {
                y: previous.y + f64::from(partial_ticks) * (current.y - previous.y),
                y_rot: rot_lerp(partial_ticks, previous.y_rot, current.y_rot),
            }
        }
    }
}

pub mod wither {
    //! Wither boss package.
}
