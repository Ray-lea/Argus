//! Community destinations share one set of columns, even when translations
//! or a larger font make the addresses and actions move below the names.
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use crate::frontend::layout::anchor_probe;

struct Community {
    id: &'static str,
    glyph: &'static str,
    title: String,
    value: &'static str,
    copy: String,
    copied: &'static str,
    join: String,
    open: fn() -> AppCommand,
}

impl Community {
    fn address(&self) -> &'static str {
        self.value.trim_start_matches("https://")
    }

    fn all() -> [Self; 3] {
        let links = &argus_app::config::manifest()["community"];
        [
            Self {
                id: "community",
                glyph: "ChatIcon",
                title: label("settings.about.community.groupTitle"),
                value: text(links, "group"),
                copy: label("settings.about.community.copy"),
                copied: "settings.about.community.number",
                join: label("settings.about.community.join"),
                open: || AppCommand::OpenCommunity,
            },
            Self {
                id: "discord",
                glyph: "DiscussionIcon",
                title: label("settings.about.discord.title"),
                value: text(links, "discord"),
                copy: label("settings.about.channel.copy"),
                copied: "settings.about.discord.link",
                join: label("settings.about.discord.join"),
                open: || AppCommand::OpenProjectPage {
                    page: "discord".into(),
                },
            },
            Self {
                id: "channel",
                glyph: "ChannelIcon",
                title: label("settings.about.channel.title"),
                value: text(links, "channel"),
                copy: label("settings.about.channel.copy"),
                copied: "settings.about.channel.link",
                join: label("settings.about.channel.join"),
                open: || AppCommand::OpenChannel,
            },
        ]
    }
}

impl Desktop {
    pub(super) fn community_links(
        &self,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let rows = Community::all();
        let widest = |field: fn(&Community) -> &str, size| {
            rows.iter()
                .map(|row| theme::text_width(field(row), theme::font(size), window, cx).ceil())
                .fold(px(0.), Pixels::max)
        };
        let title = widest(|row| &row.title, 13.);
        let address = widest(|row| row.address(), 12.);
        // Two 12 px insets and the border of a regular button.
        let copy = (widest(|row| &row.copy, 13.) + px(26.)).max(px(92.));
        let join = (widest(|row| &row.join, 13.) + px(26.)).max(px(108.));
        let inner = px(width - 2. * (INSET + 1.));
        let available = inner - px(36. + 16.) - copy - px(8.) - join;
        let stack_actions = available < title.max(address);
        let stack_address = available < title + px(24.) + address;
        let name_width = (available - address - px(24.)).min(title.max(px(172.)));

        let mut group = div()
            .id("setting-community")
            .flex()
            .flex_col()
            .px(px(INSET))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer);
        for (index, row) in rows.into_iter().enumerate() {
            let address = row.address();
            let copy_id = format!("copy-{}", row.id);
            let copy_button = self
                .btn(copy_id.clone(), row.copy.clone(), None, Tone::Plain)
                .w(copy)
                .accessibility_label(format!("{} · {}", row.title, row.copy))
                .when(self.options.test, |b| {
                    b.child(anchor_probe(copy_id, self.nav.anchors.clone()))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.copy_text(row.value.to_owned(), label(row.copied), cx);
                    cx.notify();
                }));
            let join_button = self
                .btn(row.id, row.join.clone(), None, Tone::Accent)
                .w(join)
                .accessibility_label(format!("{} · {}", row.title, row.join))
                .when(self.options.test, |b| {
                    b.child(anchor_probe(row.id, self.nav.anchors.clone()))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.request((row.open)(), None, RequestMeta::default(), window, cx);
                }));
            let details = div()
                .flex()
                .items_center()
                .gap(px(16.))
                .when(!stack_actions, |d| d.flex_1())
                .child(div().flex_shrink_0().child(self.glyph(row.glyph)))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .when(stack_address, |d| d.flex_col().gap(px(2.)))
                        .when(!stack_address, |d| d.items_center().gap(px(24.)))
                        .child(
                            div()
                                .when(!stack_address, |d| d.w(name_width))
                                .child(row.title),
                        )
                        .child(
                            div()
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(address),
                        ),
                );
            let actions = div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .child(copy_button)
                .child(join_button);
            group = group.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .when(stack_actions, |d| d.flex_col().items_stretch().gap(px(8.)))
                    .py(px(8.))
                    .when(index != 0, |d| d.border_t_1().border_color(p.stroke))
                    .child(details)
                    .child(actions),
            );
        }
        group.into_any_element()
    }
}
