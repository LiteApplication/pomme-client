//! Conversions between the SDK's types and the generated ones, which stay
//! private to the crate.

pub(crate) trait Cross<T> {
    fn cross(self) -> T;
}

macro_rules! same {
    ($($ty:ty),*) => {$(
        impl Cross<$ty> for $ty {
            fn cross(self) -> $ty {
                self
            }
        }
    )*};
}

same!((), bool, u8, u32, u64, i16, i32, i64, f32, f64, String);

impl<A: Cross<B>, B> Cross<Vec<B>> for Vec<A> {
    fn cross(self) -> Vec<B> {
        self.into_iter().map(Cross::cross).collect()
    }
}

impl<A: Cross<B>, B> Cross<Option<B>> for Option<A> {
    fn cross(self) -> Option<B> {
        self.map(Cross::cross)
    }
}

impl<A: Cross<B>, B, E: Cross<F>, F> Cross<Result<B, F>> for Result<A, E> {
    fn cross(self) -> Result<B, F> {
        self.map(Cross::cross).map_err(Cross::cross)
    }
}

impl<A: Cross<D>, B: Cross<E>, C: Cross<F>, D, E, F> Cross<(D, E, F)> for (A, B, C) {
    fn cross(self) -> (D, E, F) {
        (self.0.cross(), self.1.cross(), self.2.cross())
    }
}

/// Declares an SDK type with the fields or variants of a generated one.
macro_rules! mirror {
    (
        $wire:path =>
        $(#[$meta:meta])*
        pub struct $name:ident {
            $($(#[$field_meta:meta])* pub $field:ident: $ty:ty),* $(,)?
        }
    ) => {
        $(#[$meta])*
        pub struct $name {
            $($(#[$field_meta])* pub $field: $ty,)*
        }

        const _: () = {
            use $wire as Wire;
            use $crate::convert::Cross;

            impl Cross<$name> for Wire {
                fn cross(self) -> $name {
                    $name { $($field: self.$field.cross(),)* }
                }
            }

            impl Cross<Wire> for $name {
                fn cross(self) -> Wire {
                    Wire { $($field: self.$field.cross(),)* }
                }
            }
        };
    };
    (
        $wire:path =>
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident $(($value:ident: $ty:ty))?),* $(,)?
        }
    ) => {
        $(#[$meta])*
        pub enum $name {
            $($(#[$variant_meta])* $variant $(($ty))?,)*
        }

        const _: () = {
            use $wire as Wire;
            #[allow(unused_imports)]
            use $crate::convert::Cross;

            impl $crate::convert::Cross<$name> for Wire {
                fn cross(self) -> $name {
                    match self {
                        $(Wire::$variant $(($value))? => $name::$variant $(($value.cross()))?,)*
                    }
                }
            }

            impl $crate::convert::Cross<Wire> for $name {
                fn cross(self) -> Wire {
                    match self {
                        $($name::$variant $(($value))? => Wire::$variant $(($value.cross()))?,)*
                    }
                }
            }
        };
    };
}

/// A `mirror!`ed error enum, with the text the generated one displays.
macro_rules! mirror_error {
    (
        $wire:path =>
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($variant:ident = $text:literal),* $(,)?
        }
    ) => {
        mirror! {
            $wire =>
            $(#[$meta])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
            pub enum $name { $($variant),* }
        }

        impl $name {
            /// The host's name for the error.
            #[must_use]
            pub const fn name(&self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{} (error {})", self.name(), *self as i32)
            }
        }

        impl ::std::error::Error for $name {}
    };
}
