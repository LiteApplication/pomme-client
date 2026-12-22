//! What a mod changes about the HUD and the item tooltip through imports,
//! from any hook, worker or lifecycle call: which vanilla layers stay hidden,
//! and the lines added to the tooltip being built.

use wasmtime::StoreContextMut;
use wasmtime::component::Linker;

use crate::draw::{HudLayer, MAX_TOOLTIP_LINES, TooltipLine, TooltipSpan, truncate_at_boundary};
use crate::host::{ModState, interface};

const MAX_LINE_BYTES: usize = 256;

#[derive(Default)]
pub(crate) struct OverlayControl {
    hud: bool,
    tooltip: bool,
    hidden: Vec<HudLayer>,
    lines: Vec<TooltipLine>,
}

impl OverlayControl {
    /// `hud` and `tooltip` are whether the manifest declares `draw_hud` and
    /// `item_tooltip`.
    pub(crate) fn new(hud: bool, tooltip: bool) -> Self {
        Self {
            hud,
            tooltip,
            ..Self::default()
        }
    }

    fn set_layer_hidden(&mut self, name: &str, hidden: bool) -> bool {
        let Some(layer) = HudLayer::from_name(name).filter(|_| self.hud) else {
            return false;
        };
        self.hidden.retain(|known| *known != layer);
        if hidden {
            self.hidden.push(layer);
        }
        true
    }

    fn layer_hidden(&self, name: &str) -> bool {
        HudLayer::from_name(name).is_some_and(|layer| self.hidden.contains(&layer))
    }

    fn add_tooltip_text(&mut self, text: &str, color: Option<u32>) -> bool {
        if !self.tooltip || self.lines.len() >= MAX_TOOLTIP_LINES {
            return false;
        }
        let mut text = text.to_owned();
        truncate_at_boundary(&mut text, MAX_LINE_BYTES);
        self.lines.push(TooltipLine::Text(vec![TooltipSpan {
            text,
            color,
            bold: false,
            italic: false,
        }]));
        true
    }

    pub(crate) fn reset_call(&mut self) {
        self.lines.clear();
    }

    pub(crate) fn hidden(&self) -> &[HudLayer] {
        &self.hidden
    }

    pub(crate) fn take_lines(&mut self) -> Vec<TooltipLine> {
        std::mem::take(&mut self.lines)
    }
}

pub(crate) fn add_to_linker(linker: &mut Linker<ModState>) -> wasmtime::Result<()> {
    let mut hud = linker.instance(&interface("hud-control"))?;
    hud.func_wrap(
        "set-layer-hidden",
        |mut store: StoreContextMut<'_, ModState>, (layer, hidden): (String, bool)| {
            Ok((store.data_mut().overlay.set_layer_hidden(&layer, hidden),))
        },
    )?;
    hud.func_wrap(
        "layer-hidden",
        |store: StoreContextMut<'_, ModState>, (layer,): (String,)| {
            Ok((store.data().overlay.layer_hidden(&layer),))
        },
    )?;
    let mut tooltip = linker.instance(&interface("tooltip-control"))?;
    tooltip.func_wrap(
        "add-text",
        |mut store: StoreContextMut<'_, ModState>, (text, color): (String, Option<u32>)| {
            Ok((store.data_mut().overlay.add_tooltip_text(&text, color),))
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_are_hidden_by_name_only_for_a_hud_mod() {
        let mut other = OverlayControl::new(false, true);
        assert!(!other.set_layer_hidden("crosshair", true));
        let mut control = OverlayControl::new(true, false);
        assert!(!control.set_layer_hidden("chat", true));
        assert!(control.set_layer_hidden("crosshair", true));
        assert!(control.layer_hidden("crosshair"));
        assert_eq!(control.hidden(), [HudLayer::Crosshair]);
        assert!(control.set_layer_hidden("crosshair", false));
        assert!(control.hidden().is_empty());
    }

    #[test]
    fn tooltip_text_needs_the_hook_and_is_bounded() {
        let mut control = OverlayControl::new(false, false);
        assert!(!control.add_tooltip_text("a", None));
        let mut control = OverlayControl::new(false, true);
        for _ in 0..MAX_TOOLTIP_LINES {
            assert!(control.add_tooltip_text("a", Some(0xFF0000)));
        }
        assert!(!control.add_tooltip_text("a", None));
        assert_eq!(control.take_lines().len(), MAX_TOOLTIP_LINES);
        assert!(control.add_tooltip_text(&"x".repeat(1000), None));
        let TooltipLine::Text(spans) = &control.take_lines()[0] else {
            unreachable!()
        };
        assert_eq!(spans[0].text.len(), MAX_LINE_BYTES);
    }
}
