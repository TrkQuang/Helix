//! Cascade origin and importance levels per CSS Cascading and Inheritance Level 5.

/// Stylesheet origin ordered from lowest to highest normal priority.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CascadeOrigin {
    /// Browser default user-agent stylesheet.
    UserAgent = 0,
    /// User preference stylesheet.
    User = 1,
    /// Page author stylesheet or inline `style=""` attribute.
    Author = 2,
}

/// Declaration importance flag.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Importance {
    /// Normal declaration.
    Normal,
    /// `!important` declaration.
    Important,
}
