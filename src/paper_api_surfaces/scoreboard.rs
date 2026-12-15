pub mod numbers {
    use super::super::text::{Component, Style};

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct FixedFormat(pub Component);

    impl AsRef<Component> for FixedFormat {
        fn as_ref(&self) -> &Component {
            &self.0
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Default)]
    pub struct StyledFormat(pub Style);

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum NumberFormat {
        Blank,
        Fixed(FixedFormat),
        Styled(StyledFormat),
    }

    impl NumberFormat {
        pub const fn blank() -> Self {
            Self::Blank
        }
        pub fn no_style() -> Self {
            Self::styled(Style::default())
        }
        pub fn fixed(component: impl Into<Component>) -> Self {
            Self::Fixed(FixedFormat(component.into()))
        }
        pub fn styled(style: Style) -> Self {
            Self::Styled(StyledFormat(style))
        }
        pub fn render(&self, score: i32) -> Component {
            match self {
                Self::Blank => Component::default(),
                Self::Fixed(format) => format.0.clone(),
                Self::Styled(format) => Component {
                    style: format.0.clone(),
                    ..Component::text(score.to_string())
                },
            }
        }
    }
}
