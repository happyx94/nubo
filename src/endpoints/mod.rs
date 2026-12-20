//! Endpoint groups. Each module has a handle type you get from [`crate::Client`].

use serde::{Deserialize, Serialize};

pub mod access;
pub mod accounts;
pub mod dns;
pub mod kv;
pub mod tunnels;
pub mod workers;
pub mod zones;

/// Sort direction for list endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Ascending.
    Asc,
    /// Descending.
    Desc,
}

/// Whether all filters must match or any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Match {
    /// Every filter must match.
    All,
    /// At least one filter must match.
    Any,
}

/// Generate builder-style setters for an options struct whose fields are
/// all `Option<T>`. `name: String` fields take `impl Into<String>`, every
/// other type is taken as-is.
macro_rules! setters {
    (@one $(#[$m:meta])* $field:ident : String) => {
        $(#[$m])*
        pub fn $field(mut self, value: impl Into<String>) -> Self {
            self.$field = Some(value.into());
            self
        }
    };
    (@one $(#[$m:meta])* $field:ident : $arg:ty) => {
        $(#[$m])*
        pub fn $field(mut self, value: $arg) -> Self {
            self.$field = Some(value);
            self
        }
    };
    ($ty:ty { $($(#[$m:meta])* $field:ident : $arg:tt),* $(,)? }) => {
        impl $ty {
            $( $crate::endpoints::setters!(@one $(#[$m])* $field : $arg); )*
        }
    };
}
pub(crate) use setters;
