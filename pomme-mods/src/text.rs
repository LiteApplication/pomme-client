//! Text widths for mods. The font lives in the client, so a mod's question is
//! answered from what the client measured, and a string not measured yet is
//! estimated and queued for the client to measure before the frame is drawn.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};

use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

use crate::draw::truncate_at_boundary;
use crate::host::{ModState, interface};

const MAX_KNOWN: usize = 4096;
const MAX_WANTED: usize = 256;
const MAX_TEXT_BYTES: usize = 256;
const ESTIMATED_GLYPH_WIDTH: i32 = 6;

#[derive(Default)]
struct Widths {
    known: HashMap<String, i32>,
    wanted: BTreeSet<String>,
}

/// What the client measured, shared by every mod and worker of a host.
#[derive(Default)]
pub(crate) struct TextMetrics(Mutex<Widths>);

impl TextMetrics {
    fn lock(&self) -> MutexGuard<'_, Widths> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn width(&self, text: &str) -> i32 {
        let mut text = text.to_owned();
        truncate_at_boundary(&mut text, MAX_TEXT_BYTES);
        let mut widths = self.lock();
        if let Some(width) = widths.known.get(&text) {
            return *width;
        }
        let estimate = i32::try_from(text.chars().count())
            .unwrap_or(i32::MAX)
            .saturating_mul(ESTIMATED_GLYPH_WIDTH);
        if widths.wanted.len() < MAX_WANTED {
            widths.wanted.insert(text);
        }
        estimate
    }

    /// The strings mods asked about that have no width yet.
    pub(crate) fn take_wanted(&self) -> Vec<String> {
        std::mem::take(&mut self.lock().wanted)
            .into_iter()
            .collect()
    }

    pub(crate) fn set(&self, measured: impl IntoIterator<Item = (String, i32)>) {
        let mut widths = self.lock();
        for (text, width) in measured {
            if widths.known.len() >= MAX_KNOWN {
                widths.known.clear();
            }
            widths.known.insert(text, width);
        }
    }

    /// Drops every width, after the font changed.
    pub(crate) fn clear(&self) {
        self.lock().known.clear();
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    linker.instance(&interface("text"))?.func_wrap(
        "width",
        |store: StoreContextMut<'_, ModState>, (text,): (String,)| {
            Ok((store.data().text.width(&text),))
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_string_is_estimated_and_queued_until_measured() {
        let metrics = TextMetrics::default();
        assert_eq!(metrics.width("héllo"), 5 * ESTIMATED_GLYPH_WIDTH);
        assert_eq!(metrics.width("héllo"), 5 * ESTIMATED_GLYPH_WIDTH);
        assert_eq!(metrics.take_wanted(), ["héllo"]);
        assert!(metrics.take_wanted().is_empty());
        metrics.set([("héllo".to_owned(), 27)]);
        assert_eq!(metrics.width("héllo"), 27);
        assert!(metrics.take_wanted().is_empty());
        metrics.clear();
        assert_eq!(metrics.width("héllo"), 5 * ESTIMATED_GLYPH_WIDTH);
    }

    #[test]
    fn the_queue_and_the_table_are_bounded() {
        let metrics = TextMetrics::default();
        for i in 0..MAX_WANTED + 10 {
            metrics.width(&i.to_string());
        }
        assert_eq!(metrics.take_wanted().len(), MAX_WANTED);
        metrics.set((0..MAX_KNOWN + 1).map(|i| (i.to_string(), 1)));
        assert_eq!(metrics.lock().known.len(), 1);
    }
}
