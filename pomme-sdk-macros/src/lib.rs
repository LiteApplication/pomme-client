//! The macros behind `pomme-sdk`; use them through that crate.

use std::fs;
use std::path::PathBuf;

use pomme_mods::{
    BLOCKS_DIR, BlockCache, BlockDef, CacheType, Hook, MAIN_INSTANCE, Manifest, SettingValue,
};
use proc_macro::{Span, TokenStream};
use proc_macro2::{Ident, Literal, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::{Fields, ItemFn, ItemStruct, LitStr, Type, parse_macro_input};

const SUPPORTED_HOOKS: [Hook; 14] = [
    Hook::FramesIn,
    Hook::FramesOut,
    Hook::Events,
    Hook::BuildView,
    Hook::FilterInput,
    Hook::Hud,
    Hook::LocalPlayer,
    Hook::ItemTooltip,
    Hook::BlockCache,
    Hook::Screens,
    Hook::RawInput,
    Hook::Interaction,
    Hook::Chat,
    Hook::Sound,
];
const HANDLER_HOOKS: [Hook; 2] = [Hook::BuildView, Hook::FilterInput];
const FRAMES_HOOKS: [Hook; 2] = [Hook::FramesIn, Hook::FramesOut];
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
const MANIFEST_FILE: &str = "pomme.mod.json";
const STATE_HINT: &str = "declare it under \"state\" in pomme.mod.json";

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

fn block_hidden(id: &str) -> Ident {
    format_ident!("__pomme_block_{id}")
}

fn block_const(id: &str) -> Ident {
    format_ident!("__POMME_HAS_BLOCK_{}", id.to_ascii_uppercase())
}

/// The blocks of the mod's `blocks/` folder, next to the manifest, that
/// declare a cache.
fn cached_blocks(manifest_file: &std::path::Path) -> Result<Vec<(String, BlockCache)>, String> {
    let Some(dir) = manifest_file.parent().map(|dir| dir.join(BLOCKS_DIR)) else {
        return Ok(Vec::new());
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    let mut cached = Vec::new();
    for file in files {
        let name = file
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let json = fs::read_to_string(&file).map_err(|e| format!("cannot read {name}: {e}"))?;
        let block = BlockDef::parse(&json).map_err(|e| format!("{name}: {e}"))?;
        if let Some(cache) = block.cache {
            cached.push((block.id, cache));
        }
    }
    Ok(cached)
}

fn rust_ident(text: &str, span: proc_macro2::Span) -> syn::Result<Ident> {
    syn::parse_str::<Ident>(text)
        .map(|mut ident| {
            ident.set_span(span);
            ident
        })
        .map_err(|_| {
            syn::Error::new(
                span,
                format!("{text:?} cannot be a Rust name; rename it in the block file"),
            )
        })
}

/// `blocks::<id>`: the cache values of one block as a typed struct, with an
/// enum for each of its `enum` fields, all read from the block file.
fn block_module(
    id: &str,
    cache: &BlockCache,
    span: proc_macro2::Span,
) -> syn::Result<TokenStream2> {
    let module = rust_ident(id, span)?;
    let mut enums = Vec::new();
    let mut fields = Vec::new();
    let mut defaults = Vec::new();
    let mut values = Vec::new();
    for field in &cache.fields {
        let name = rust_ident(&field.name, span)?;
        let default = field.default;
        let (ty, default_value, value) = match &field.ty {
            CacheType::Bool => (
                quote!(bool),
                quote!(#default != 0),
                quote!(::pomme_sdk::blocks::CacheValue::Flag(self.#name)),
            ),
            CacheType::U8 { .. } => (
                quote!(u8),
                quote!(#default as u8),
                quote!(::pomme_sdk::blocks::CacheValue::Number(u32::from(self.#name))),
            ),
            CacheType::U16 { .. } => (
                quote!(u16),
                quote!(#default as u16),
                quote!(::pomme_sdk::blocks::CacheValue::Number(u32::from(self.#name))),
            ),
            CacheType::Enum(choices) => {
                let enum_name = rust_ident(&pascal_case(&field.name), span)?;
                let variants = choices
                    .iter()
                    .map(|choice| rust_ident(&pascal_case(choice), span))
                    .collect::<syn::Result<Vec<_>>>()?;
                let texts = choices.iter();
                let default_variant = &variants[default as usize];
                enums.push(quote! {
                    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
                    pub enum #enum_name {
                        #(#variants),*
                    }

                    impl #enum_name {
                        fn text(self) -> &'static str {
                            match self {
                                #(Self::#variants => #texts),*
                            }
                        }
                    }

                    impl ::core::default::Default for #enum_name {
                        fn default() -> Self {
                            Self::#default_variant
                        }
                    }
                });
                (
                    quote!(#enum_name),
                    quote!(#enum_name::#default_variant),
                    quote!(::pomme_sdk::blocks::CacheValue::Choice(self.#name.text().to_owned())),
                )
            }
        };
        fields.push(quote!(pub #name: #ty));
        defaults.push(quote!(#name: #default_value));
        values.push(value);
    }
    Ok(quote! {
        pub mod #module {
            #(#enums)*

            #[derive(Clone, Copy, Debug, PartialEq, Eq)]
            pub struct State {
                #(#fields),*
            }

            impl ::core::default::Default for State {
                fn default() -> Self {
                    Self { #(#defaults),* }
                }
            }

            impl State {
                #[doc(hidden)]
                pub fn __pomme_values(self) -> ::std::vec::Vec<::pomme_sdk::blocks::CacheValue> {
                    ::std::vec![#(#values),*]
                }
            }
        }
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
    let cached = cached_blocks(&path).map_err(|e| syn::Error::new(literal.span(), e))?;
    if !cached.is_empty() && !manifest.declares(Hook::BlockCache) {
        return Err(syn::Error::new(
            literal.span(),
            "blocks declare a cache; add \"block_cache\" to \"hooks\" in pomme.mod.json",
        ));
    }
    let block_modules = cached
        .iter()
        .map(|(id, cache)| block_module(id, cache, literal.span()))
        .collect::<syn::Result<Vec<_>>>()?;
    let block_ids: Vec<&String> = cached.iter().map(|(id, _)| id).collect();
    let block_names: Vec<String> = cached
        .iter()
        .map(|(id, _)| format!("{}:{id}", manifest.id))
        .collect();
    let block_hidden_names: Vec<Ident> = block_ids.iter().map(|id| block_hidden(id)).collect();
    let block_consts: Vec<Ident> = block_ids.iter().map(|id| block_const(id)).collect();
    let block_checks: Vec<TokenStream2> = block_ids
        .iter()
        .zip(&block_consts)
        .map(|(id, has)| {
            let message = format!("block {id} declares a cache and has no #[block({id})] handler");
            quote! {
                if !PommeMod::#has {
                    return ::std::result::Result::Err(::std::string::String::from(#message));
                }
            }
        })
        .collect();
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
        quote! {
            hud::Drawn {
                elements: ::std::vec::Vec::new(),
                hide_layers: ::std::vec::Vec::new(),
            }
        }
    };
    let item_tooltip = if manifest.declares(Hook::ItemTooltip) {
        quote! { ::pomme_sdk::tooltip::lines(&stack, advanced) }
    } else {
        quote! { ::std::vec::Vec::new() }
    };
    let draw_screen = if manifest.declares(Hook::Screens) {
        quote! { ::pomme_sdk::screens::draw(&frame) }
    } else {
        quote! { screens::ScreenUi { ops: ::std::vec::Vec::new(), buttons: ::std::vec::Vec::new() } }
    };
    let screen_clicked = if manifest.declares(Hook::Screens) {
        quote! { ::pomme_sdk::screens::clicked(&screen, &button); }
    } else {
        quote! {}
    };
    let raw_input = if manifest.declares(Hook::RawInput) {
        quote! { ::pomme_sdk::raw_input::dispatch(call) }
    } else {
        quote! { ::pomme_sdk::ActionResult::Pass }
    };
    let interact = if manifest.declares(Hook::Interaction) {
        quote! { ::pomme_sdk::interaction::dispatch(call) }
    } else {
        quote! { ::pomme_sdk::ActionResult::Pass }
    };
    let pass_verdict = quote! { chat::Verdict { result: ::pomme_sdk::ActionResult::Pass, text: ::std::option::Option::None } };
    let chat = manifest.declares(Hook::Chat);
    let chat_received = if chat {
        quote! { ::pomme_sdk::chat::dispatch_received(call) }
    } else {
        pass_verdict.clone()
    };
    let chat_send = if chat {
        quote! { ::pomme_sdk::chat::dispatch_send(call) }
    } else {
        pass_verdict
    };
    let run_command = if chat {
        quote! { ::pomme_sdk::chat::run_command(call) }
    } else {
        quote! { ::std::result::Result::Err(::std::string::String::from("the mod registers no commands")) }
    };
    let register_commands = if chat {
        quote! { ::pomme_sdk::chat::register_commands(); }
    } else {
        quote! {}
    };
    let sound = if manifest.declares(Hook::Sound) {
        quote! { ::pomme_sdk::sound::dispatch(call) }
    } else {
        quote! { sound::SoundVerdict { result: ::pomme_sdk::ActionResult::Pass, sound: call.sound } }
    };
    let handlers = HANDLER_HOOKS
        .iter()
        .chain(&FRAMES_HOOKS)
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
    let worker_names: Vec<&str> = std::iter::once(MAIN_INSTANCE)
        .chain(manifest.workers.iter().map(String::as_str))
        .collect();
    let worker_hidden_names: Vec<Ident> = worker_names
        .iter()
        .map(|name| worker_hidden(name))
        .collect();
    let hook_names = manifest.hooks.iter().map(|hook| hook.name());
    let key_ids = manifest.keybinds.iter().map(|key| &key.id);
    let lifecycle = LIFECYCLE.iter().map(|event| {
        let method = format_ident!("{event}");
        let hidden = lifecycle_hidden(event);
        if *event == REGISTER {
            return quote! {
                fn #method() -> ::std::result::Result<(), ::std::string::String> {
                    #(#block_checks)*
                    ::pomme_sdk::events::begin(ids::MOD_ID, ids::HOOKS, ids::KEYBINDS);
                    #(#handlers)*
                    let own = PommeMod::#hidden();
                    #register_commands
                    ::pomme_sdk::events::finish(own)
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

        #[doc(hidden)]
        pub mod blocks {
            #(#block_modules)*
        }

        #[allow(unused_imports)]
        const _: () = {
            use ::pomme_sdk::bindings::exports::pomme::mods::{
                block_handler, chat, events, frames, hud, input, interaction, lifecycle,
                payload_handler, raw_input, screens, sound, tooltip, view, worker_handler,
            };

            #[doc(hidden)]
            trait BlockDefaults {
                #(
                    const #block_consts: bool = false;

                    fn #block_hidden_names(
                        _: &::pomme_sdk::blocks::BlockQuery,
                    ) -> ::std::vec::Vec<::pomme_sdk::blocks::CacheValue> {
                        ::std::vec::Vec::new()
                    }
                )*
            }

            impl<T> BlockDefaults for T {}

            impl block_handler::Guest for PommeMod {
                fn compute_cache(
                    query: block_handler::CacheQuery,
                ) -> ::std::result::Result<
                    ::std::vec::Vec<block_handler::CacheValue>,
                    ::std::string::String,
                > {
                    let query = ::pomme_sdk::blocks::BlockQuery::new(query);
                    match query.block() {
                        #(#block_names => ::std::result::Result::Ok(PommeMod::#block_hidden_names(&query)),)*
                        other => ::std::result::Result::Err(::std::format!(
                            "{other} has no cache handler"
                        )),
                    }
                }
            }

            #[doc(hidden)]
            trait WorkerDefaults {
                #(fn #worker_hidden_names(_: &str, _: &[u8]) {})*
            }

            impl<T> WorkerDefaults for T {}

            impl worker_handler::Guest for PommeMod {
                fn on_message(from: ::std::string::String, data: ::std::vec::Vec<u8>) {
                    match ::pomme_sdk::worker::name().as_str() {
                        #(#worker_names => PommeMod::#worker_hidden_names(&from, &data),)*
                        _ => {}
                    }
                }
            }
            use ::pomme_sdk::frames::Defaults as _;
            use ::pomme_sdk::hooks::Defaults as _;
            use ::pomme_sdk::lifecycle::{Defaults as _, RegisterDefault as _};

            impl lifecycle::Guest for PommeMod {
                #(#lifecycle)*
            }

            impl events::Guest for PommeMod {
                fn on_event(call: events::EventCall) -> ::pomme_sdk::ActionResult {
                    ::pomme_sdk::events::dispatch(call)
                }
            }

            impl view::Guest for PommeMod {
                fn build_view(mut view: ::pomme_sdk::RenderView) -> ::pomme_sdk::RenderView {
                    #build_view
                    view
                }
            }

            impl hud::Guest for PommeMod {
                fn draw_hud(frame: hud::Frame) -> hud::Drawn {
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

            impl screens::Guest for PommeMod {
                fn draw_screen(frame: screens::ScreenFrame) -> screens::ScreenUi {
                    #draw_screen
                }

                fn clicked(screen: ::std::string::String, button: ::std::string::String) {
                    #screen_clicked
                }
            }

            impl raw_input::Guest for PommeMod {
                fn on_raw_input(call: raw_input::RawCall) -> ::pomme_sdk::ActionResult {
                    #raw_input
                }
            }

            impl interaction::Guest for PommeMod {
                fn on_interact(call: interaction::InteractCall) -> ::pomme_sdk::ActionResult {
                    #interact
                }
            }

            impl chat::Guest for PommeMod {
                fn on_received(call: chat::ReceivedCall) -> chat::Verdict {
                    #chat_received
                }

                fn on_send(call: chat::SentCall) -> chat::Verdict {
                    #chat_send
                }

                fn run_command(
                    call: chat::CommandCall,
                ) -> ::std::result::Result<(), ::std::string::String> {
                    #run_command
                }
            }

            impl frames::Guest for PommeMod {
                fn on_frame_in(frame: ::std::vec::Vec<u8>) -> frames::FrameVerdict {
                    PommeMod::__pomme_frames_in(&frame)
                }

                fn on_frame_out(frame: ::std::vec::Vec<u8>) -> frames::FrameVerdict {
                    PommeMod::__pomme_frames_out(&frame)
                }

                fn on_config_frame_in(frame: ::std::vec::Vec<u8>) -> frames::FrameVerdict {
                    PommeMod::__pomme_config_frames_in(&frame)
                }

                fn on_config_frame_out(frame: ::std::vec::Vec<u8>) -> frames::FrameVerdict {
                    PommeMod::__pomme_config_frames_out(&frame)
                }
            }

            impl sound::Guest for PommeMod {
                fn on_sound(call: sound::SoundCall) -> sound::SoundVerdict {
                    #sound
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

/// Marks a function as the mod's handler for the packet frames that go one
/// way: `#[frames(inbound)]` for the game-phase frames the server sent
/// (needs the `frames_in` hook) and `#[frames(outbound)]` for the ones that
/// go to it (needs `frames_out`). `config_inbound` and `config_outbound` are
/// the same for the configuration phase. The function takes the frame's bytes,
/// the packet id first, and returns a `FrameVerdict`. It runs on the mod's
/// `frames` instance, which has its own memory and does not run `register`.
#[proc_macro_attribute]
pub fn frames(args: TokenStream, item: TokenStream) -> TokenStream {
    let direction = parse_macro_input!(args as Ident);
    let function = parse_macro_input!(item as ItemFn);
    expand_frames(&direction, &function)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_frames(direction: &Ident, function: &ItemFn) -> syn::Result<TokenStream2> {
    let (hook, config) = match direction.to_string().as_str() {
        "inbound" => (Hook::FramesIn, false),
        "outbound" => (Hook::FramesOut, false),
        "config_inbound" => (Hook::FramesIn, true),
        "config_outbound" => (Hook::FramesOut, true),
        _ => {
            return Err(syn::Error::new(
                direction.span(),
                format!(
                    "unknown direction {direction}, expected inbound, outbound, \
                     config_inbound or config_outbound"
                ),
            ));
        }
    };
    let handler = &function.sig.ident;
    let (hidden, has) = if config {
        (
            format_ident!("__pomme_config_{}", hook.name()),
            format_ident!("__POMME_HAS_CONFIG_{}", hook.name().to_ascii_uppercase()),
        )
    } else {
        (
            format_ident!("__pomme_{}", hook.name()),
            handler_const(hook),
        )
    };
    let declares = declares_trait(hook);
    Ok(quote! {
        #function

        impl crate::PommeMod {
            #[doc(hidden)]
            pub const #has: bool = true;

            #[doc(hidden)]
            pub fn #hidden(__pomme_frame: &[u8]) -> ::pomme_sdk::frames::FrameVerdict {
                #handler(__pomme_frame)
            }
        }

        const _: fn() = || {
            fn declared<T: ::pomme_sdk::hooks::#declares>() {}
            declared::<crate::PommeMod>();
        };
    })
}

/// Marks a function as the cache handler of a block of the mod:
/// `#[block(pipe)]` for `blocks/pipe.json`. It takes a `&BlockQuery` and
/// returns the block's generated `blocks::pipe::State`, whose fields are the
/// ones the block file declares under `cache`. The manifest must declare the
/// `block_cache` hook.
#[proc_macro_attribute]
pub fn block(args: TokenStream, item: TokenStream) -> TokenStream {
    let id = parse_macro_input!(args as Ident);
    let function = parse_macro_input!(item as ItemFn);
    expand_block(&id, &function)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_block(id: &Ident, function: &ItemFn) -> syn::Result<TokenStream2> {
    let id_text = id.to_string();
    let handler = &function.sig.ident;
    let hidden = block_hidden(&id_text);
    let has = block_const(&id_text);
    Ok(quote! {
        #function

        impl crate::PommeMod {
            #[doc(hidden)]
            pub const #has: bool = true;

            #[doc(hidden)]
            pub fn #hidden(
                __pomme_query: &::pomme_sdk::blocks::BlockQuery,
            ) -> ::std::vec::Vec<::pomme_sdk::blocks::CacheValue> {
                let state: crate::blocks::#id::State = #handler(__pomme_query);
                state.__pomme_values()
            }
        }

        const _: fn() = || {
            fn declared<T: ::pomme_sdk::hooks::DeclaresBlockCache>() {}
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

fn worker_hidden(name: &str) -> Ident {
    format_ident!("__pomme_worker_{}", name.replace('-', "_"))
}

fn own_manifest(path: Option<&LitStr>, span: proc_macro2::Span) -> syn::Result<Manifest> {
    let literal = path
        .cloned()
        .unwrap_or_else(|| LitStr::new(MANIFEST_FILE, span));
    let json = fs::read_to_string(manifest_path(&literal)?)
        .map_err(|e| syn::Error::new(span, format!("cannot read the manifest: {e}")))?;
    Manifest::parse(&json).map_err(|e| syn::Error::new(span, e))
}

/// `name` and the optional `manifest = "path"` of a `#[worker]` or `#[state]`.
fn manifest_option(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<LitStr> {
    meta.value()?.parse()
}

/// Marks a function as the handler of the messages sent to a worker instance
/// declared under `workers` in the manifest, or to `main`:
/// `#[worker(voice)] fn handle(from: &str, data: &[u8])`.
#[proc_macro_attribute]
pub fn worker(args: TokenStream, item: TokenStream) -> TokenStream {
    let function = parse_macro_input!(item as ItemFn);
    let mut name = None;
    let mut manifest = None;
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("manifest") {
            manifest = Some(manifest_option(&meta)?);
        } else if let Some(ident) = meta.path.get_ident() {
            name = Some(ident.clone());
        } else {
            return Err(meta.error("expected a worker name"));
        }
        Ok(())
    });
    parse_macro_input!(args with parser);
    let Some(name) = name else {
        return syn::Error::new(Span::call_site().into(), "name the worker: #[worker(name)]")
            .into_compile_error()
            .into();
    };
    expand_worker(&name, manifest.as_ref(), &function)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn expand_worker(
    name: &Ident,
    manifest: Option<&LitStr>,
    function: &ItemFn,
) -> syn::Result<TokenStream2> {
    let manifest = own_manifest(manifest, name.span())?;
    let known = name == MAIN_INSTANCE || manifest.workers.iter().any(|worker| name == worker);
    if !known {
        return Err(syn::Error::new(
            name.span(),
            format!("the manifest declares no worker {name}, add it to \"workers\""),
        ));
    }
    let handler = &function.sig.ident;
    let hidden = worker_hidden(&name.to_string());
    Ok(quote! {
        #function

        impl crate::PommeMod {
            #[doc(hidden)]
            pub fn #hidden(from: &str, data: &[u8]) {
                #handler(from, data)
            }
        }
    })
}

struct StateArgs {
    owner: Option<String>,
    name: Option<String>,
    manifest: Option<LitStr>,
}

fn state_args(args: TokenStream) -> syn::Result<StateArgs> {
    let mut parsed = StateArgs {
        owner: None,
        name: None,
        manifest: None,
    };
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("manifest") {
            parsed.manifest = Some(manifest_option(&meta)?);
            return Ok(());
        }
        let slot = if meta.path.is_ident("owner") {
            &mut parsed.owner
        } else if meta.path.is_ident("name") {
            &mut parsed.name
        } else {
            return Err(meta.error("expected `owner`, `name` or `manifest`"));
        };
        *slot = Some(manifest_option(&meta)?.value());
        Ok(())
    });
    syn::parse::Parser::parse(parser, args)?;
    Ok(parsed)
}

fn field_type_name(ty: &Type) -> syn::Result<String> {
    let text = quote!(#ty).to_string().replace(' ', "");
    let name = match text.as_str() {
        "Vec<u8>" => "bytes",
        "bool" | "u8" | "u16" | "u32" | "u64" | "i8" | "i16" | "i32" | "i64" | "f32" | "f64" => {
            &text
        }
        _ => {
            return Err(syn::Error::new_spanned(
                ty,
                "a state field is a bool, an integer, f32, f64 or Vec<u8>",
            ));
        }
    };
    Ok(name.to_owned())
}

fn snake_case(pascal: &str) -> String {
    let mut out = String::new();
    for (at, c) in pascal.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if at > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Declares a state segment from a struct of `bool`, integer, `f32`, `f64`
/// and `Vec<u8>` fields. The struct must match the segment of the same name
/// under `state` in the manifest, which the compiler checks; it gets
/// `read()` and `update(|value| ..)`. `#[state(name = "camera")]` names the
/// segment, and `#[state(owner = "copperworks")]` declares a segment of a mod
/// this one requires or suggests, whose layout the host checks at run time.
#[proc_macro_attribute]
pub fn state(args: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as ItemStruct);
    state_args(args)
        .and_then(|args| expand_state(&args, &item))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// The `state` entry of the manifest that matches a struct, as the macro's
/// `name:type,...` layout string describes it.
fn manifest_entry(segment: &str, layout: &str) -> String {
    let fields = layout
        .split(',')
        .filter_map(|field| field.split_once(':'))
        .map(|(name, ty)| format!("[\"{name}\",\"{ty}\"]"))
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"name\":\"{segment}\",\"layout\":[{fields}]}}")
}

fn expand_state(args: &StateArgs, item: &ItemStruct) -> syn::Result<TokenStream2> {
    let Fields::Named(fields) = &item.fields else {
        return Err(syn::Error::new_spanned(
            item,
            "a state struct has named fields",
        ));
    };
    let ident = &item.ident;
    let segment = args
        .name
        .clone()
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    let names: Vec<&Ident> = fields
        .named
        .iter()
        .filter_map(|f| f.ident.as_ref())
        .collect();
    let types: Vec<&Type> = fields.named.iter().map(|f| &f.ty).collect();
    let layout = names
        .iter()
        .zip(&types)
        .map(|(name, ty)| Ok(format!("{name}:{}", field_type_name(ty)?)))
        .collect::<syn::Result<Vec<_>>>()?
        .join(",");
    let owner = match &args.owner {
        Some(owner) => owner.clone(),
        None => {
            let manifest = own_manifest(args.manifest.as_ref(), ident.span())?;
            let decl = manifest
                .state
                .iter()
                .find(|decl| decl.name == segment)
                .ok_or_else(|| {
                    syn::Error::new(
                        ident.span(),
                        format!(
                            "the manifest has no state segment {segment:?}, {STATE_HINT}: {}",
                            manifest_entry(&segment, &layout)
                        ),
                    )
                })?;
            if decl.fingerprint() != layout {
                return Err(syn::Error::new(
                    ident.span(),
                    format!(
                        "the struct holds {layout:?} but the manifest declares {:?} for {segment:?}, the struct's entry is {}",
                        decl.fingerprint(),
                        manifest_entry(&segment, &layout)
                    ),
                ));
            }
            manifest.id
        }
    };
    Ok(quote! {
        #item

        impl ::pomme_sdk::state::Segment for #ident {
            const OWNER: &'static str = #owner;
            const NAME: &'static str = #segment;
            const LAYOUT: &'static str = #layout;

            fn encode(&self) -> ::std::vec::Vec<u8> {
                let mut out = ::std::vec::Vec::new();
                #(::pomme_sdk::state::StateField::encode(&self.#names, &mut out);)*
                out
            }

            fn decode(data: &[u8]) -> ::std::option::Option<Self> {
                let mut input = data;
                let value = Self {
                    #(#names: <#types as ::pomme_sdk::state::StateField>::decode(&mut input)?,)*
                };
                input.is_empty().then_some(value)
            }
        }

        impl #ident {
            /// The segment as it is now.
            pub fn read() -> ::std::result::Result<Self, ::pomme_sdk::state::StateError> {
                ::pomme_sdk::state::read::<Self>()
            }

            /// Changes the segment; see `pomme_sdk::state::update`.
            pub fn update<R>(
                change: impl ::std::ops::FnMut(&mut Self) -> R,
            ) -> ::std::result::Result<R, ::pomme_sdk::state::StateError> {
                ::pomme_sdk::state::update::<Self, R>(change)
            }
        }
    })
}
