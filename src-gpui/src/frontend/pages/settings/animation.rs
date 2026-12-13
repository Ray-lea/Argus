//! Motion: the interface motion switch, the chart animation choice (both
//! shown in the onboarding as well), and the rendering GPU choice.
use super::*;
use crate::frontend::widgets::{OpenSelect, Pick};
use crate::settings::{GraphicsAdapter, SelectedAdapter, adapter_ordinals};

/// The rendering GPU list's id and anchor.
const GPU_SELECT: &str = "graphicsAdapter";

/// The listings of the graphics adapters that Settings asks for: one as it
/// opens (`poll_settings`), one each time the rendering GPU list opens
/// (`gpu_list_opened`). One asked for while another runs follows it, so a
/// list opened meanwhile waits for a listing that started after it opened.
#[derive(Default)]
pub(in crate::frontend) struct AdapterListing {
    running: bool,
    again: bool,
}

impl AdapterListing {
    /// Asks for a listing: true when one is to start now.
    fn ask(&mut self) -> bool {
        if self.running {
            self.again = true;
            return false;
        }
        self.running = true;
        true
    }

    /// A listing came back: true when another is to start, one having been
    /// asked for while it ran.
    fn done(&mut self) -> bool {
        self.running = std::mem::take(&mut self.again);
        self.running
    }
}

/// Takes the graphics adapters as listed again over those `held`: true
/// when they changed.
fn take_adapters(held: &mut Vec<SelectedAdapter>, listed: Vec<SelectedAdapter>) -> bool {
    if *held == listed {
        return false;
    }
    *held = listed;
    true
}

/// The rendering GPU list for the adapters `listed`, `current` being the
/// choice saved: Automatic, each card, and last a saved card not listed,
/// as unavailable. Gives the labels, what each stands for, and which is
/// selected.
fn gpu_choices(
    listed: &[SelectedAdapter],
    current: &GraphicsAdapter,
) -> (Vec<String>, Vec<GraphicsAdapter>, Option<usize>) {
    let ordinals = adapter_ordinals(listed);
    let mut choices = Vec::with_capacity(listed.len() + 2);
    let mut labels = Vec::with_capacity(listed.len() + 2);
    choices.push(GraphicsAdapter::Auto);
    labels.push(label("settings.motion.gpu.auto"));
    for (adapter, ordinal) in listed.iter().zip(ordinals) {
        let short = clipped_gpu(&adapter.name);
        labels.push(match ordinal {
            Some(index) => tr!("settings.motion.gpu.numbered", name = short, index = index),
            None => short,
        });
        choices.push(GraphicsAdapter::Adapter(adapter.clone()));
    }
    let selected = match current {
        GraphicsAdapter::Auto => Some(0),
        GraphicsAdapter::Adapter(saved) => match saved.select(listed) {
            Some(index) => Some(index + 1),
            None => {
                let fallback = if saved.name.is_empty() {
                    format!("0x{:04X}:0x{:04X}", saved.vendor_id, saved.device_id)
                } else {
                    clipped_gpu(&saved.name)
                };
                labels.push(tr!("settings.motion.gpu.unavailable", name = fallback));
                choices.push(GraphicsAdapter::Adapter(saved.clone()));
                Some(choices.len() - 1)
            }
        },
    };
    (labels, choices, selected)
}

/// Saves what the picked option of the rendering GPU list stands for.
fn gpu_pick(choices: Vec<GraphicsAdapter>) -> Pick {
    Rc::new(move |this: &mut Desktop, index, window, cx| {
        if let Some(choice) = choices.get(index) {
            this.request(
                crate::app_command::AppCommand::SetGraphicsAdapter {
                    adapter: choice.clone(),
                },
                Some(Answer::Settings),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
    })
}

/// The rendering GPU list opened (`open`): it is held until a listing that
/// starts now, or follows the one running, comes back. True when a listing
/// is to start.
fn gpu_list_opened(listing: &mut AdapterListing, open: Option<&mut OpenSelect>) -> bool {
    if let Some(open) = open.filter(|open| open.id == GPU_SELECT) {
        open.listing = true;
    }
    listing.ask()
}

/// A listing of the graphics adapters came back: those `held` take its
/// list, and the rendering GPU list, if `open`, the options made from it,
/// held still while another listing follows. Gives whether the adapters
/// changed, and whether another listing is to start.
fn adapters_listed(
    listing: &mut AdapterListing,
    held: &mut Vec<SelectedAdapter>,
    current: &GraphicsAdapter,
    open: Option<&mut OpenSelect>,
    listed: Vec<SelectedAdapter>,
) -> (bool, bool) {
    let again = listing.done();
    let changed = take_adapters(held, listed);
    if let Some(open) = open.filter(|open| open.id == GPU_SELECT) {
        let (labels, choices, selected) = gpu_choices(held, current);
        open.relist(labels, selected, gpu_pick(choices), again);
    }
    (changed, again)
}

fn clipped_gpu(name: &str) -> String {
    const MAX: usize = 56;
    if name.chars().count() <= MAX {
        name.to_owned()
    } else {
        name.chars().take(MAX - 1).chain(Some('…')).collect()
    }
}

impl Desktop {
    /// The interface motion toggle (also used by the onboarding).
    pub(in crate::frontend) fn motion_toggle(
        &self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.toggle(
            id.to_owned(),
            label("settings.motion.ui.title"),
            if self.frame_pressure.reduced() {
                self.prefs
                    .get::<Option<bool>>("motion.ui", None)
                    .unwrap_or_else(crate::platform::system_motion)
            } else {
                !cx.reduce_motion()
            },
            false,
            |this, on, window, cx| {
                this.preference("uiMotion", json!(if on { "on" } else { "off" }), window, cx);
            },
            window,
            cx,
        )
    }

    /// The chart animation choice, labelled with frame rates (also used by the onboarding).
    pub(in crate::frontend) fn chart_select(
        &self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let limit = u32::from(self.current_frame_limit());
        let fps = |mode| {
            let native = (1.
                / motion::frame_period(mode, window.refresh_interval(cx)).as_secs_f64())
            .round() as u32;
            if limit == 0 {
                native
            } else {
                native.min(limit)
            }
        };
        let modes = ["fluid", "balanced", "pixel", "off"];
        let current = self
            .prefs
            .get::<Option<String>>("motion.chartMode", None)
            .unwrap_or_else(|| {
                if crate::platform::system_motion() {
                    "fluid"
                } else {
                    "off"
                }
                .into()
            });
        self.select(
            id.to_owned(),
            label("settings.motion.chart.title"),
            vec![
                tr!(
                    "settings.motion.chart.fluid",
                    fps = fps(motion::Mode::Fluid)
                ),
                tr!(
                    "settings.motion.chart.balanced",
                    fps = fps(motion::Mode::Balanced)
                ),
                label("settings.motion.chart.pixel"),
                label("settings.motion.chart.off"),
            ],
            modes.iter().position(|m| *m == current),
            false,
            move |this, index, window, cx| {
                this.preference("motion.chartMode", json!(modes[index]), window, cx);
            },
            cx,
        )
    }

    /// The graphics card that draws the interface while hardware acceleration
    /// is on (`set_graphics_adapter`). Faded (`superseded`) while hardware
    /// acceleration is off, yet still openable so the choice is ready when
    /// hardware acceleration is turned back on.
    pub(super) fn gpu_select(&self, superseded: bool, cx: &mut Context<Self>) -> AnyElement {
        let (labels, choices, selected) = gpu_choices(
            &self.held.settings.graphics_adapters,
            &self.held.settings.graphics_adapter,
        );
        let pick = gpu_pick(choices);
        self.select_relisted(
            GPU_SELECT,
            label("settings.motion.gpu.title"),
            labels,
            selected,
            superseded,
            |this, _, cx| this.gpu_list_opening(cx),
            move |this, index, window, cx| pick(this, index, window, cx),
            cx,
        )
    }

    /// The rendering GPU list opened: lists the graphics adapters again and
    /// holds the list until they take the place of its options, so a card
    /// taken out since it was last listed cannot be picked from it. A
    /// fixture keeps the adapters it gives.
    fn gpu_list_opening(&mut self, cx: &mut Context<Self>) {
        if self.options.fixture.is_none()
            && gpu_list_opened(&mut self.adapter_listing, self.overlay.select.as_mut())
        {
            self.list_graphics_adapters(cx);
        }
    }

    /// Lists the graphics adapters again as Settings opens: a card plugged
    /// in while Argus runs reads in the rendering GPU list, and a chosen
    /// card taken out reads as unavailable (`gpu_choices`). A fixture keeps
    /// the adapters it gives.
    pub(super) fn read_graphics_adapters(&mut self, cx: &mut Context<Self>) {
        if self.options.fixture.is_none() && self.adapter_listing.ask() {
            self.list_graphics_adapters(cx);
        }
    }

    /// Lists the graphics adapters off the interface thread; what comes back
    /// goes to the rendering GPU list (`adapters_listed`), or only to the
    /// adapters held once the list has closed or gone with its page
    /// (`drop_select`).
    fn list_graphics_adapters(&mut self, cx: &mut Context<Self>) {
        let listing = cx
            .background_executor()
            .spawn(async { crate::settings::list_graphics_adapters(true) });
        cx.spawn(async move |this, cx| {
            let listed = listing.await;
            let _ = this.update(cx, |this, cx| {
                let current = this.held.settings.graphics_adapter.clone();
                let (changed, again) = adapters_listed(
                    &mut this.adapter_listing,
                    &mut this.held.settings.graphics_adapters,
                    &current,
                    this.overlay.select.as_mut(),
                    listed,
                );
                if again {
                    this.list_graphics_adapters(cx);
                }
                let open = this.overlay.select.as_ref();
                if changed || open.is_some_and(|open| open.id == GPU_SELECT) {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AdapterListing, GPU_SELECT, adapters_listed, gpu_choices, gpu_list_opened, gpu_pick,
        take_adapters,
    };
    use crate::frontend::state::OverlayModalState;
    use crate::frontend::widgets::OpenSelect;
    use crate::settings::{GraphicsAdapter, SelectedAdapter};
    use std::time::Instant;

    fn adapter(vendor_id: u32, device_id: u32, bus: u32, name: &str) -> SelectedAdapter {
        SelectedAdapter {
            vendor_id,
            device_id,
            sub_sys_id: Some(0x1234_5678),
            pci: Some((bus, 0, 0)),
            name: name.into(),
        }
    }

    /// The rendering GPU list as `gpu_select` opens it on the adapters held.
    fn opened(id: &str, held: &[SelectedAdapter], current: &GraphicsAdapter) -> OpenSelect {
        let (options, choices, selected) = gpu_choices(held, current);
        OpenSelect {
            id: id.to_owned().into(),
            options,
            selected,
            active: selected.unwrap_or(0),
            anchor: Default::default(),
            pick: gpu_pick(choices),
            opened: std::time::Instant::now(),
            scroll: gpui_kit::gpui::ScrollHandle::new(),
            again: None,
            listing: false,
        }
    }

    /// The rendering GPU list opened while Settings lists the adapters is
    /// held until a listing that started after it opened comes back, and
    /// then shows that listing: a card plugged in meanwhile is there to
    /// pick, one taken out is gone, and the saved choice stays selected.
    /// Another drop-down open as a listing comes back is left as it is.
    #[test]
    fn an_open_gpu_list_takes_the_adapters_listed_after_it_opened() {
        let internal = adapter(0x8086, 0x46a6, 0, "Contoso Integrated Graphics");
        let external = adapter(0x10de, 0x2684, 5, "Contoso External Graphics");
        let docked = adapter(0x1002, 0x7480, 7, "Contoso Dock Graphics");
        let current = GraphicsAdapter::Adapter(internal.clone());
        let mut listing = AdapterListing::default();
        let mut held = vec![internal.clone(), external.clone()];

        assert!(listing.ask(), "Settings opens and lists the adapters");
        let mut open = opened(GPU_SELECT, &held, &current);
        assert!(!gpu_list_opened(&mut listing, Some(&mut open)));
        assert!(open.listing, "held until a listing started after it opened");

        let before = vec![internal.clone(), external.clone()];
        let (changed, again) =
            adapters_listed(&mut listing, &mut held, &current, Some(&mut open), before);
        assert!(
            !changed && again,
            "the listing from before it opened is followed"
        );
        assert!(open.listing);

        let after = vec![internal.clone(), docked.clone()];
        let (changed, again) = adapters_listed(
            &mut listing,
            &mut held,
            &current,
            Some(&mut open),
            after.clone(),
        );
        assert!(changed && !again);
        assert!(!open.listing);
        assert_eq!(held, after);
        let (options, choices, selected) = gpu_choices(&after, &current);
        assert_eq!(open.options, options);
        assert_eq!(open.selected, selected);
        assert_eq!(selected, Some(1));
        assert_eq!(
            choices,
            [
                GraphicsAdapter::Auto,
                GraphicsAdapter::Adapter(internal.clone()),
                GraphicsAdapter::Adapter(docked),
            ]
        );

        let mut other = opened("chartMode", &held, &current);
        let shown = other.options.clone();
        assert!(listing.ask(), "nothing runs: a listing starts at once");
        let (changed, again) = adapters_listed(
            &mut listing,
            &mut held,
            &current,
            Some(&mut other),
            vec![internal, external],
        );
        assert!(changed && !again);
        assert_eq!(other.options, shown);
        assert!(!other.listing);
    }

    /// The rendering GPU list opened, and another page shown with the
    /// keyboard (Ctrl+1, which leaves the list open where a click outside
    /// closes it) before the adapters listed for it come back: the list goes
    /// with its page, as does one still rolling up, and the listing then
    /// only replaces the adapters held. No list is left on the page that
    /// came to pick a card from.
    #[test]
    fn a_gpu_list_left_with_its_page_takes_no_listing_back() {
        let internal = adapter(0x8086, 0x46a6, 0, "Contoso Integrated Graphics");
        let external = adapter(0x10de, 0x2684, 5, "Contoso External Graphics");
        let current = GraphicsAdapter::Adapter(internal.clone());
        let mut listing = AdapterListing::default();
        let mut held = vec![internal.clone(), external.clone()];
        let mut overlay = OverlayModalState {
            select: Some(opened(GPU_SELECT, &held, &current)),
            select_leaving: Some((opened("chartMode", &held, &current), Instant::now())),
            ..Default::default()
        };
        assert!(gpu_list_opened(&mut listing, overlay.select.as_mut()));
        assert!(overlay.select.as_ref().is_some_and(|open| open.listing));

        // `FrontendAction::Page`, as Ctrl+1 asks for the Processes page.
        overlay.drop_select();
        assert!(overlay.select.is_none() && overlay.select_leaving.is_none());

        let listed = vec![internal];
        let (changed, again) = adapters_listed(
            &mut listing,
            &mut held,
            &current,
            overlay.select.as_mut(),
            listed.clone(),
        );
        assert!(changed && !again);
        assert_eq!(held, listed);
        assert!(overlay.select.is_none() && overlay.select_leaving.is_none());
    }

    /// The list read again replaces the one held, so that a card plugged in
    /// can be chosen and a chosen card taken out no longer matches (and
    /// reads as unavailable); a list that did not change draws nothing.
    #[test]
    fn adapters_listed_again_follow_cards_plugged_in_and_out() {
        let internal = adapter(0x8086, 0x46a6, 0, "Contoso Integrated Graphics");
        let external = adapter(0x10de, 0x2684, 5, "Contoso External Graphics");
        let chosen = external.clone();
        let mut held = vec![internal.clone()];
        assert_eq!(chosen.select(&held), None);

        assert!(take_adapters(
            &mut held,
            vec![internal.clone(), external.clone()]
        ));
        assert_eq!(chosen.select(&held), Some(1));
        assert!(!take_adapters(
            &mut held,
            vec![internal.clone(), external.clone()]
        ));

        assert!(take_adapters(&mut held, vec![internal.clone()]));
        assert_eq!(held, [internal]);
        assert_eq!(chosen.select(&held), None);
    }
}
