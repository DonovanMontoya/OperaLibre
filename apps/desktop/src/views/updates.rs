use rune::{El, col, el, row, text};

use crate::state::AppState;
use crate::theme::{Palette, ty};
use crate::updates::UpdateStatus;
use crate::views::{primary_button, secondary_button};

pub fn overlay(s: &AppState, p: &Palette) -> El {
    let (message, action) = match &s.update_status {
        UpdateStatus::Idle => ("Check the stable release for this Mac.".into(), None),
        UpdateStatus::Checking => ("Checking for updates…".into(), None),
        UpdateStatus::Checked(offer) => match &offer.version {
            Some(version) => (
                format!("OperaLibre Desktop {version} is available."),
                Some(primary_button(
                    "install-update",
                    "Install and restart",
                    None,
                    p,
                    AppState::install_update,
                )),
            ),
            None => (offer.message.clone(), None),
        },
        UpdateStatus::Installing => ("Downloading and verifying the update…".into(), None),
        UpdateStatus::Failed(message) => (
            message.clone(),
            Some(primary_button(
                "retry-update",
                "Check again",
                None,
                p,
                AppState::check_for_updates,
            )),
        ),
        UpdateStatus::Installed => (
            "Update installed. Quit and reopen OperaLibre Desktop to finish.".into(),
            None,
        ),
    };
    let mut actions = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(secondary_button(
            "close-updates",
            "Close",
            None,
            false,
            p,
            |s: &mut AppState| s.show_updates = false,
        ));
    if let Some(button) = action {
        actions = actions.child(button);
    }
    el().key("update-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(rune::Color::BLACK.alpha(0.4))
        .center()
        .child(
            col()
                .key("update-dialog")
                .role("dialog")
                .label("Software update")
                .modal(false, |s: &mut AppState| s.show_updates = false)
                .w(440.0)
                .padding(24.0)
                .gap(16.0)
                .radius(16.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline_strong)
                .child(
                    text("Software update")
                        .font(ty::section_title())
                        .color(p.primary),
                )
                .child(
                    text(message)
                        .font(ty::body())
                        .color(p.secondary)
                        .wrap_anywhere(),
                )
                .child(actions),
        )
}
