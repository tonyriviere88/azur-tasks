//! The updater's place in the window: a badge beside the title, *Auto update* in the application
//! menu, and what a click on either does. The updater itself is [`crate::update`].

use super::{App, AppMenu};
use crate::ui::icons::icon;
use crate::ui::theme::Theme;
use crate::update::{Badge, Every};
use azur::components::{galley_baseline, galley_on_baseline, menu_divider, menu_header};
use azur::components::{submenu, tooltip, Menu, MenuItem};
use azur::tokens::{radius, row, space};
use azur_egui_theme as azur;
use egui::{pos2, vec2, CornerRadius, Rect, Sense, Ui};

/// The badge's glyph, the size `TitleBar` draws the mark beside it.
const GLYPH: f32 = 16.0;
/// Inside the badge: the room either side, and between its glyph and its text.
const PAD: f32 = space::S2;
const GAP: f32 = space::S1;

impl App {
    /// Take in what the updater's threads have said: the answer to a *Check now*, and an install
    /// that has finished — the new build is in place of this one, so start it and go.
    pub(super) fn drain_updates(&mut self, ctx: &egui::Context) {
        let drained = self.updater.drain();
        match drained.told {
            Some(Ok(text)) => self.toast(text, false),
            Some(Err(text)) => self.toast(text, true),
            None => {}
        }
        if let Some(exe) = drained.installed {
            // Written first, so the new process opens as this window is now.
            self.sync_settings(ctx);
            self.settings.flush();
            match crate::update::relaunch(&exe) {
                Ok(()) => self.pending_exit = true,
                Err(why) => self.toast(why, true),
            }
        }
    }

    /// Carry out a choice from the badge's menu or from *Auto update*.
    pub(super) fn update_command(&mut self, command: Command) {
        match command {
            // Asked for by name, so a version skipped earlier is offered again if it is still the
            // newest: somebody checking by hand wants to hear about it.
            Command::Check => {
                self.update_skip.clear();
                self.updater.check_now();
            }
            Command::Every(every) => self.update_every = every,
            Command::Install => self.updater.install(),
            Command::ReleasePage => {
                if let Some(release) = self.updater.release() {
                    if let Err(why) = crate::sys::actions::open_url(&release.page) {
                        self.toast(why, true);
                    }
                }
            }
            Command::Skip => {
                if let Some(release) = self.updater.release() {
                    self.update_skip = release.version.clone();
                }
            }
        }
    }
}

/// What the updater's menus ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    /// *Check now*: ask GitHub at once, and say what it answered.
    Check,
    /// How often to ask.
    Every(Every),
    /// Download the release on offer, put it in place of this executable and restart into it.
    Install,
    /// The release's page on GitHub.
    ReleasePage,
    /// Hide this offer until a later release is out.
    Skip,
}

/// *Auto update*, in the application menu: *Check now*, and then how often the window asks by
/// itself — one choice of three, ticked.
pub(super) fn auto_update_menu(ui: &mut Ui, every: Every, chosen: &mut Option<AppMenu>) {
    submenu(ui, MenuItem::new("Auto update").icon(&icon::download), |ui| {
        if ui.add(MenuItem::new("Check now")).clicked() {
            *chosen = Some(AppMenu::Update(Command::Check));
        }
        menu_divider(ui);
        for choice in Every::ALL {
            if ui
                .add(MenuItem::new(choice.label()).selected(every == choice))
                .clicked()
            {
                *chosen = Some(AppMenu::Update(Command::Every(choice)));
            }
        }
    });
}

fn text_of(badge: &Badge) -> String {
    match badge {
        Badge::Available { version } => version.clone(),
        Badge::Downloading { version, percent } => format!("{version} · {percent}%"),
        Badge::Failed { .. } => "Update failed".into(),
    }
}

/// The badge's width. A download is measured at 100 %, so the badge does not grow with the number.
fn width_of(painter: &egui::Painter, t: &Theme, badge: &Badge) -> f32 {
    let widest = match badge {
        Badge::Downloading { version, .. } => text_of(&Badge::Downloading {
            version: version.clone(),
            percent: 100,
        }),
        _ => text_of(badge),
    };
    let text = painter
        .layout_no_wrap(widest, t.fonts.body.clone(), t.text.secondary)
        .size()
        .x;
    (PAD + GLYPH + GAP + text + PAD).ceil()
}

/// The update badge, after the title, and the menu it opens.
///
/// Quiet on purpose: `text-secondary` and no fill until it is hovered, like the caption buttons,
/// because an update is news and not an alarm. A download in progress is not clickable — there is
/// nothing to choose until it has finished or failed.
///
/// Called right after `TitleBar::show`, in the same `ui`, for the reason `app_menu` gives.
pub(super) fn badge(ui: &mut Ui, t: &Theme, badge: &Badge, current: &str) -> Option<AppMenu> {
    let bar = ui.min_rect();
    // Where `TitleBar` ends its title: `space-3` in, the mark, `space-2`, the text.
    let title = ui.painter().layout_no_wrap(
        crate::PRODUCT_NAME.to_owned(),
        t.fonts.body.clone(),
        t.text.secondary,
    );
    let left = bar.left() + space::S3 + 16.0 + space::S2 + title.size().x + space::S2;
    let rect = Rect::from_min_size(
        pos2(left.round(), (bar.center().y - row::DENSE * 0.5).round()),
        vec2(width_of(ui.painter(), t, badge), row::DENSE),
    );
    let busy = matches!(badge, Badge::Downloading { .. });
    let sense = if busy { Sense::hover() } else { Sense::click() };
    let response = ui.interact(rect, ui.id().with("update-badge"), sense);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let lit = open || (response.hovered() && !busy);
    if lit {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(radius::SMALL), t.bg.control_hover);
    }
    let ink = if lit { t.text.primary } else { t.text.secondary };
    let glyph = Rect::from_min_size(
        pos2(rect.left() + PAD, rect.center().y - GLYPH * 0.5),
        vec2(GLYPH, GLYPH),
    );
    match badge {
        Badge::Failed { .. } => azur::icons::warning(ui.painter(), glyph, ink),
        _ => icon::download(ui.painter(), glyph, ink),
    }
    // On the title's own baseline, which is a line box centred in the bar.
    let baseline = bar.center().y - title.size().y * 0.5 + galley_baseline(&title);
    let text = ui
        .painter()
        .layout_no_wrap(text_of(badge), t.fonts.body.clone(), ink);
    galley_on_baseline(ui.painter(), glyph.right() + GAP, baseline, text);

    let name = crate::PRODUCT_NAME;
    let (version, tip) = match badge {
        Badge::Available { version } => (
            version,
            format!("{name} {version} is available — click to update"),
        ),
        Badge::Downloading { version, .. } => (version, format!("Downloading {name} {version}")),
        Badge::Failed { version, why } => (version, why.clone()),
    };
    let mut chosen = None;
    if !busy {
        Menu::new(&response).min_width(200.0).show(ui.ctx(), |ui| {
            menu_header(ui, &format!("{name} {version} · you have {current}"));
            let install = match badge {
                Badge::Failed { .. } => "Try again",
                _ => "Update and restart",
            };
            if ui
                .add(MenuItem::new(install).icon(&icon::download))
                .clicked()
            {
                chosen = Some(AppMenu::Update(Command::Install));
            }
            if ui
                .add(MenuItem::new("What's new").icon(&icon::external))
                .clicked()
            {
                chosen = Some(AppMenu::Update(Command::ReleasePage));
            }
            // Not offered once an install has been tried: a failure is something to retry or read
            // about, and hiding it would only hide the reason.
            if matches!(badge, Badge::Available { .. })
                && ui.add(MenuItem::new("Skip this version")).clicked()
            {
                chosen = Some(AppMenu::Update(Command::Skip));
            }
        });
    }
    if !open {
        tooltip(response, &tip);
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2};

    /// One frame of a title bar with the badge in it: what it chose, and every text painted.
    fn frame(
        ctx: &egui::Context,
        shown: &Badge,
        events: Vec<Event>,
    ) -> (Option<AppMenu>, Vec<(String, Rect)>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500.0, 400.0))),
            events,
            ..Default::default()
        };
        let mut chosen = None;
        let out = ctx.run_ui(input, |ui| {
            egui::Panel::top("title")
                .exact_size(row::TITLE_BAR)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let mark = |_: &egui::Painter, _: Rect, _: egui::Color32| {};
                    azur::components::TitleBar::new(crate::PRODUCT_NAME)
                        .icon(&mark)
                        .show(ui);
                    chosen = badge(ui, &Theme::dark(), shown, "1.0.0");
                });
        });
        let texts = out
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => {
                    Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
                }
                _ => None,
            })
            .collect();
        (chosen, texts)
    }

    fn click(at: Pos2) -> [Vec<Event>; 2] {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        [
            vec![Event::PointerMoved(at), button(true)],
            vec![button(false)],
        ]
    }

    /// The badge has to win the pointer over the caption it sits on, which otherwise takes every
    /// press as a window drag; and each entry has to ask for what it says.
    #[test]
    fn the_badge_opens_a_menu_that_installs_or_skips() {
        for (label, want) in [
            ("Update and restart", Command::Install),
            ("What's new", Command::ReleasePage),
            ("Skip this version", Command::Skip),
        ] {
            let ctx = egui::Context::default();
            crate::ui::theme::install(&ctx, &Theme::dark());
            let offer = Badge::Available {
                version: "1.2.0".into(),
            };
            let find = |texts: &[(String, Rect)], label: &str| {
                let found = texts.iter().find(|(text, _)| text == label);
                found.unwrap_or_else(|| panic!("no {label:?} in {texts:?}")).1
            };
            frame(&ctx, &offer, Vec::new());
            let (_, texts) = frame(&ctx, &offer, Vec::new());
            let title = find(&texts, crate::PRODUCT_NAME);
            let version = find(&texts, "1.2.0");
            assert!(version.left() > title.right(), "{version:?} over {title:?}");

            for events in click(version.center()) {
                frame(&ctx, &offer, events);
            }
            frame(&ctx, &offer, Vec::new());
            let (_, texts) = frame(&ctx, &offer, Vec::new());
            let mut chosen = None;
            for events in click(find(&texts, label).center()) {
                chosen = chosen.or(frame(&ctx, &offer, events).0);
            }
            assert!(
                matches!(chosen, Some(AppMenu::Update(got)) if got == want),
                "{label} did not ask for {want:?}"
            );
        }
    }

    #[test]
    fn a_download_does_not_change_width_as_it_goes() {
        let ctx = egui::Context::default();
        crate::ui::theme::install(&ctx, &Theme::dark());
        let mut widths = Vec::new();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            widths = [0, 40, 100]
                .map(|percent| {
                    let badge = Badge::Downloading {
                        version: "1.2.0".into(),
                        percent,
                    };
                    width_of(ui.painter(), &Theme::dark(), &badge)
                })
                .to_vec();
        });
        assert!(widths.windows(2).all(|pair| pair[0] == pair[1]), "{widths:?}");
    }
}
