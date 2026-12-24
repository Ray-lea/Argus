//! A DirectWrite fallback map depends on the ordered fallback list and
//! the system font collection, not the requesting face's weight or style.
use super::*;

impl DirectWriteState {
    pub(super) fn shared_fallback(
        &mut self,
        list: &FontFallbacks,
        factory: &IDWriteFactory5,
    ) -> Option<IDWriteFontFallback> {
        if let Some(map) = self.fallback_maps.get(list) {
            return Some(map.clone());
        }
        let map = Self::generate_font_fallbacks(list, factory, &self.system_font_collection)
            .log_err()
            .flatten()?;
        self.fallback_maps.insert(list.clone(), map.clone());
        Some(map)
    }
}

#[cfg(test)]
mod tests {
    use super::{DirectWriteTextSystem, Font, FontFallbacks, FontWeight, PlatformTextSystem};

    #[test]
    fn fallback_maps_share_equal_lists_but_preserve_priority() -> anyhow::Result<()> {
        let fonts = DirectWriteTextSystem::new()?;
        let select = |weight, order: [&str; 2]| {
            fonts.font_id(&Font {
                family: "Segoe UI".into(),
                weight,
                fallbacks: Some(FontFallbacks::from_fonts(
                    order.into_iter().map(str::to_owned).collect(),
                )),
                ..Default::default()
            })
        };
        let order = ["Consolas", "Arial"];
        let a = select(FontWeight::NORMAL, order)?;
        let b = select(FontWeight::BOLD, order)?;
        let c = select(FontWeight::NORMAL, ["Arial", "Consolas"])?;
        let state = fonts.state.read();
        assert_eq!(state.fallback_maps.len(), 2);
        let map = |id: gpui::FontId| state.fonts[id.0].fallbacks.as_ref().unwrap();
        assert_eq!(map(a), map(b));
        assert_ne!(map(a), map(c));
        Ok(())
    }
}
