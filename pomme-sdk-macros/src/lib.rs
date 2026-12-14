//! The macros behind `pomme-sdk`; use them through that crate.

use std::fs;
use std::path::PathBuf;

use pomme_mods::{Hook, Manifest, SettingValue};
use proc_macro::{Span, TokenStream};
use proc_macro2::{Ident, Literal, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::{ItemFn, LitStr, parse_macro_input};

const SUPPORTED_HOOKS: [Hook; 6] = [
    Hook::Events,
    Hook::BuildView,
    Hook::FilterInput,
    Hook::Hud,
    Hook::LocalPlayer,
    Hook::ItemTooltip,
];
const HANDLER_HOOKS: [Hook; 2] = [Hook::BuildView, Hook::FilterInput];
const LIFECYCLE_EVENTS: [(&str, &str, &str); 7] = [
    ("unload", "ClientLifecycleEvents", "client_stopping"),
    ("tick_start", "ClientTickEvents", "start_client_tick"),
    ("tick_end", "ClientTickEvents", "end_client_tick"),
    ("join", "ClientPlayConnectionEvents", "join"),
    ("disconnect", "ClientPlayConnectionEvents", "disconnect"),
    (
        "resources_reloaded",
        "ClientLifecycleEvents",
        "resources_reloaded",
    ),
    ("config_changed", "ConfigEvents", "changed"),
];
const LIFECYCLE: [&str; 8] = [
    "register",
    "unload",
    "tick_start",
    "tick_end",
    "join",
    "disconnect",
    "resources_reloaded",
    "config_changed",
];

const REGISTER: &str = "register";

fn setting_type(default: &SettingValue) -> (TokenStream2, TokenStream2) {
    match default {
        SettingValue::Bool(value) => (quote!(bool), quote!(#value)),
        SettingValue::Int(value) => {
            let literal = Literal::i64_suffixed(*value);
            (quote!(i64), quote!(#literal))
        }
        SettingValue::Float(value) => {
            let literal = Literal::f64_suffixed(*value);
            (quote!(f64), quote!(#literal))
        }
        SettingValue::Choice(value) | SettingValue::Text(value) => (
            quote!(::std::string::String),
            quote!(::std::string::String::from(#value)),
        ),
    }
}

fn pascal_case(snake: &str) -> String {
    snake
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect()
}

fn declares_trait(hook: Hook) -> Ident {
    format_ident!("Declares{}", pascal_case(hook.name()))
}

fn handler_hidden(hook: Hook) -> Ident {
    format_ident!("__pomme_{}", hook.name())
}

fn handler_const(hook: Hook) -> Ident {
    format_ident!("__POMME_HAS_{}", hook.name().to_ascii_uppercase())
}

fn lifecycle_hidden(event: &str) -> Ident {
    format_ident!("__pomme_{event}")
}

fn manifest_path(literal: &LitStr) -> syn::Result<PathBuf> {
    let relative = PathBuf::from(literal.value());
    let from_crate = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(|dir| PathBuf::from(dir).join(&relative))
        .filter(|path| path.is_file());
    let from_source = PathBuf::from(Span::call_site().file())
        .parent()
        .map(|dir| dir.join(&relative))
        .filter(|path| path.is_file());
    from_crate
        .or(from_source)
        .and_then(|path| path.canonicalize().ok())
        .ok_or_else(|| {
            syn::Error::new(
                literal.span(),
                format!("{:?} was not found next to Cargo.toml", literal.value()),
            )
        })
}

fn const_name(prefix: &str, id: &str) -> Ident {
    let upper: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format_ident!("{prefix}{upper}")
}

/// Reads the mod's manifest at compile time and wires the mod to the host.
///
/// Generates `PommeMod`, the `ids` module with one constant per manifest id,
/// and the component exports. Place it once, at the crate root.
#[proc_macro]
pub fn mod_main(input: TokenStream) -> TokenStream {
    let literal = parse_macro_input!(input as LitStr);
    expand_mod_main(&literal)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_mod_main(literal: &LitStr) -> syn::Result<TokenStream2> {
    let path = manifest_path(literal)?;
    let json = fs::read_to_string(&path)
        .map_err(|e| syn::Error::new(literal.span(), format!("cannot read the manifest: {e}")))?;
    let manifest = Manifest::parse(&json).map_err(|e| syn::Error::new(literal.span(), e))?;
    if let Some(hook) = manifest.hooks.iter().find(|h| !SUPPORTED_HOOKS.contains(h)) {
        return Err(syn::Error::new(
            literal.span(),
            format!(
                "hook {:?} is not supported by this SDK version",
                hook.name()
            ),
        ));
    }
    let path = path.to_string_lossy().into_owned();
    let mod_id = &manifest.id;
    let keys = manifest.keybinds.iter().map(|key| {
        let name = const_name("KEY_", &key.id);
        let id = &key.id;
        quote! { pub const #name: ::pomme_sdk::Identifier = ::pomme_sdk::Identifier::new(#mod_id, #id); }
    });
    let settings = manifest.settings.iter().map(|setting| {
        let name = const_name("SETTING_", &setting.id);
        let id = &setting.id;
        let (ty, default) = setting_type(&setting.default_value());
        quote! { pub const #name: ::pomme_sdk::Setting<#ty> = ::pomme_sdk::Setting::new(#id, || #default); }
    });
    let declarations = manifest.hooks.iter().map(|hook| {
        let declares = declares_trait(*hook);
        quote! { impl ::pomme_sdk::hooks::#declares for PommeMod {} }
    });
    let build_view = if manifest.declares(Hook::BuildView) {
        quote! {
            PommeMod::__pomme_build_view(&mut view);
            ::pomme_sdk::events::WorldRenderEvents::build_view().invoke(&mut view);
        }
    } else {
        quote! {}
    };
    let filter_input = if manifest.declares(Hook::FilterInput) {
        quote! {
            PommeMod::__pomme_filter_input(&mut frame);
            ::pomme_sdk::events::ClientInputEvents::filter_input().invoke(&mut frame);
        }
    } else {
        quote! {}
    };
    let draw_hud = if manifest.declares(Hook::Hud) {
        quote! { ::pomme_sdk::hud::draw(&frame) }
    } else {
        quote! { ::std::vec::Vec::new() }
    };
    let item_tooltip = if manifest.declares(Hook::ItemTooltip) {
        quote! { ::pomme_sdk::tooltip::lines(&stack, advanced) }
    } else {
        quote! { ::std::vec::Vec::new() }
    };
    let handlers = HANDLER_HOOKS
        .iter()
        .filter(|hook| manifest.declares(**hook))
        .map(|hook| {
            let has = handler_const(*hook);
            let name = hook.name();
            quote! { if PommeMod::#has { ::pomme_sdk::events::note_handler(#name); } }
        })
        .collect::<Vec<_>>();
    let channels = manifest.server.iter().flat_map(|server| {
        server.channels.iter().map(move |path| {
            let name = const_name("CHANNEL_", path);
            let namespace = &server.namespace;
            quote! { pub const #name: ::pomme_sdk::Identifier = ::pomme_sdk::Identifier::new(#namespace, #path); }
        })
    });
    let hook_names = manifest.hooks.iter().map(|hook| hook.name());
    let key_ids = manifest.keybinds.iter().map(|key| &key.id);
    let lifecycle = LIFECYCLE.iter().map(|event| {
        let method = format_ident!("{event}");
        let hidden = lifecycle_hidden(event);
        if *event == REGISTER {
            return quote! {
                fn #method() -> ::std::result::Result<(), ::std::string::String> {
                    ::pomme_sdk::events::begin(ids::MOD_ID, ids::HOOKS, ids::KEYBINDS);
                    #(#handlers)*
                    ::pomme_sdk::events::finish(PommeMod::#hidden())
                }
            };
        }
        let event_call = LIFECYCLE_EVENTS
            .iter()
            .find(|(name, ..)| name == event)
            .map(|(_, group, accessor)| {
                let group = format_ident!("{group}");
                let accessor = format_ident!("{accessor}");
                quote! { ::pomme_sdk::events::#group::#accessor().invoke(); }
            });
        quote! {
            fn #method() {
                PommeMod::#hidden();
                #event_call
            }
        }
    });
    Ok(quote! {
        const _: &str = include_str!(#path);

        pub struct PommeMod;

        pub mod ids {
            pub const MOD_ID: &str = #mod_id;
            #[doc(hidden)]
            pub const HOOKS: &[&str] = &[#(#hook_names),*];
            #[doc(hidden)]
            pub const KEYBINDS: &[&str] = &[#(#key_ids),*];
            #(#keys)*
            #(#settings)*
            #(#channels)*
        }

        #(#declarations)*

        #[allow(unused_imports)]
        const _: () = {
            use ::pomme_sdk::bindings::exports::pomme::mods::{
                events, hud, input, lifecycle, payload_handler, tooltip, view,
            };
            use ::pomme_sdk::hooks::Defaults as _;
            use ::pomme_sdk::lifecycle::{Defaults as _, RegisterDefault as _};

            impl lifecycle::Guest for PommeMod {
                #(#lifecycle)*
            }

            impl events::Guest for PommeMod {
                fn on_event(event: events::Event) {
                    ::pomme_sdk::events::dispatch(event);
                }
            }

            impl view::Guest for PommeMod {
                fn build_view(mut view: ::pomme_sdk::RenderView) -> ::pomme_sdk::RenderView {
                    #build_view
                    view
                }
            }

            impl hud::Guest for PommeMod {
                fn draw_hud(frame: hud::Frame) -> ::std::vec::Vec<hud::Element> {
                    #draw_hud
                }
            }

            impl tooltip::Guest for PommeMod {
                fn item_tooltip(
                    stack: ::pomme_sdk::tooltip::ItemStack,
                    advanced: bool,
                ) -> ::std::vec::Vec<tooltip::Line> {
                    #item_tooltip
                }
            }

            impl payload_handler::Guest for PommeMod {
                fn on_payload(channel: ::std::string::String, data: ::std::vec::Vec<u8>) {
                    ::pomme_sdk::network::dispatch(&channel, &data);
                }
            }

            impl input::Guest for PommeMod {
                fn filter_input(mut frame: ::pomme_sdk::InputFrame) -> ::pomme_sdk::InputFrame {
                    #filter_input
                    frame
                }
            }
        };

        ::pomme_sdk::bindings::export!(PommeMod with_types_in ::pomme_sdk::bindings);
    })
}

/// Marks a function as the mod's handler for one of the manifest's hooks:
/// `#[hook(build_view)]` or `#[hook(filter_input)]`. The manifest must declare
/// the hook. A declared hook needs a handler or a listener on its events, which
/// registration checks.
#[proc_macro_attribute]
pub fn hook(args: TokenStream, item: TokenStream) -> TokenStream {
    let name = parse_macro_input!(args as Ident);
    let function = parse_macro_input!(item as ItemFn);
    expand_hook(&name, &function)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_hook(name: &Ident, function: &ItemFn) -> syn::Result<TokenStream2> {
    let hook = name
        .to_string()
        .parse::<Hook>()
        .ok()
        .filter(|hook| HANDLER_HOOKS.contains(hook))
        .ok_or_else(|| {
            let supported: Vec<_> = HANDLER_HOOKS.iter().map(|h| h.name()).collect();
            syn::Error::new(
                name.span(),
                format!(
                    "unknown hook {name}, expected one of {}",
                    supported.join(", ")
                ),
            )
        })?;
    let handler = &function.sig.ident;
    let hidden = handler_hidden(hook);
    let has = handler_const(hook);
    let declares = declares_trait(hook);
    let ty = match hook {
        Hook::BuildView => quote!(::pomme_sdk::RenderView),
        _ => quote!(::pomme_sdk::InputFrame),
    };
    Ok(quote! {
        #function

        impl crate::PommeMod {
            #[doc(hidden)]
            pub const #has: bool = true;

            #[doc(hidden)]
            pub fn #hidden(__pomme_arg: &mut #ty) {
                #handler(__pomme_arg)
            }
        }

        const _: fn() = || {
            fn declared<T: ::pomme_sdk::hooks::#declares>() {}
            declared::<crate::PommeMod>();
        };
    })
}

/// Marks a function as the mod's handler for a lifecycle event: `register`,
/// `unload`, `tick_start`, `tick_end`, `join`, `disconnect`,
/// `resources_reloaded` or `config_changed`. Events without a handler do
/// nothing.
#[proc_macro_attribute]
pub fn lifecycle(args: TokenStream, item: TokenStream) -> TokenStream {
    let name = parse_macro_input!(args as Ident);
    let function = parse_macro_input!(item as ItemFn);
    expand_lifecycle(&name, &function)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_lifecycle(name: &Ident, function: &ItemFn) -> syn::Result<TokenStream2> {
    let event = name.to_string();
    if !LIFECYCLE.contains(&event.as_str()) {
        return Err(syn::Error::new(
            name.span(),
            format!(
                "unknown lifecycle event {name}, expected one of {}",
                LIFECYCLE.join(", ")
            ),
        ));
    }
    let handler = &function.sig.ident;
    let hidden = lifecycle_hidden(&event);
    if event == REGISTER {
        return Ok(quote! {
            #function

            impl crate::PommeMod {
                #[doc(hidden)]
                pub fn #hidden() -> ::std::result::Result<(), ::std::string::String> {
                    ::pomme_sdk::lifecycle::RegisterResult::into_register(#handler())
                }
            }
        });
    }
    Ok(quote! {
        #function

        impl crate::PommeMod {
            #[doc(hidden)]
            pub fn #hidden() {
                #handler()
            }
        }
    })
}
