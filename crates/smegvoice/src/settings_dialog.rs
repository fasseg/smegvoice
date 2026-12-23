//! The settings dialog, shown on top of the main window.

use iced::theme::{Mode, Palette};
use iced::widget::{
    Column, Row, button, center, checkbox, column, container, mouse_area, opaque, row, scrollable, space, text,
};
use iced::{Border, Color, Element, Fill, Theme};

use crate::store::Settings;
use crate::theme::{SYSTEM, Themes, muted, quiet_button};
use crate::ui::Message;

const SCALES: [f32; 6] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5];
const THEME_COLUMNS: usize = 3;

pub fn view<'a>(settings: &'a Settings, themes: &'a Themes, system: Mode, has_tray: bool) -> Element<'a, Message> {
    let header = row![
        text("Settings").size(20),
        space().width(Fill),
        button("Close").style(quiet_button).on_press(Message::SettingsClose),
    ]
    .align_y(iced::Alignment::Center);

    let content = column![
        appearance(settings, themes, system),
        behaviour(settings, has_tray),
        text(concat!("SmegVoice ", env!("CARGO_PKG_VERSION"), " · License: ", env!("CARGO_PKG_LICENSE")))
            .size(12)
            .style(muted),
    ]
    .spacing(20)
    .padding(iced::Padding::ZERO.right(14));

    let dialog = container(column![header, scrollable(content)].spacing(14))
        .width(580)
        .padding(20)
        .style(|theme: &Theme| {
            let p = theme.extended_palette();
            container::Style {
                background: Some(p.background.base.color.into()),
                border: Border { radius: 10.0.into(), width: 1.0, color: p.background.strong.color },
                ..Default::default()
            }
        });

    // The backdrop dims and blocks the main window; clicking it closes the dialog.
    opaque(
        mouse_area(center(opaque(dialog)).padding(20).style(|_: &Theme| container::Style {
            background: Some(Color { a: 0.6, ..Color::BLACK }.into()),
            ..Default::default()
        }))
        .on_press(Message::SettingsClose),
    )
}

fn appearance<'a>(settings: &'a Settings, themes: &'a Themes, system: Mode) -> Element<'a, Message> {
    let names: Vec<&str> = std::iter::once(SYSTEM).chain(themes.list.iter().map(|t| t.name.as_str())).collect();
    let mut grid = Column::new().spacing(8);
    for names in names.chunks(THEME_COLUMNS) {
        let mut line = Row::new().spacing(8);
        for name in names {
            line = line.push(theme_button(name, themes.palette(name, system), settings.theme == *name));
        }
        for _ in names.len()..THEME_COLUMNS {
            line = line.push(space().width(Fill));
        }
        grid = grid.push(line);
    }

    let scales = Row::with_children(SCALES.iter().map(|&s| {
        button(text(format!("{:.0} %", s * 100.0)).size(14))
            .style(if settings.ui_scale == s { button::primary } else { quiet_button })
            .on_press(Message::UiScale(s))
            .into()
    }))
    .spacing(6);

    let mut col = column![text("Theme").size(16), grid].spacing(8);
    if settings.theme != SYSTEM && themes.find(&settings.theme).is_none() {
        col = col.push(problem(format!("Theme \"{}\" was not found; using the default.", settings.theme)));
    }
    for p in &themes.problems {
        col = col.push(problem(p.clone()));
    }
    col.push(
        text(format!("\"{SYSTEM}\" follows your desktop. Put your own themes in {}", Themes::dir().display()))
            .size(13)
            .style(muted),
    )
    .push(space().height(6))
    .push(text("Interface size").size(16))
    .push(scales)
    .into()
}

fn behaviour(settings: &Settings, has_tray: bool) -> Element<'_, Message> {
    let mut col = column![
        text("Window and tray").size(16),
        checkbox(has_tray && settings.close_to_tray)
            .label("Keep running in the tray when the window is closed")
            .on_toggle_maybe(has_tray.then_some(Message::CloseToTray)),
        checkbox(has_tray && settings.start_hidden)
            .label("Start hidden in the tray")
            .on_toggle_maybe(has_tray.then_some(Message::StartHidden)),
    ]
    .spacing(8);
    if !has_tray {
        col = col.push(
            text("Your desktop has no system tray, so closing the window quits SmegVoice.").size(13).style(muted),
        );
    }
    col.into()
}

/// A button painted in the colours of the theme it selects.
fn theme_button(name: &str, palette: Palette, selected: bool) -> Element<'_, Message> {
    let dot = |c: Color| {
        container(space()).width(12).height(12).style(move |_: &Theme| container::Style {
            background: Some(c.into()),
            border: Border { radius: 6.0.into(), ..Default::default() },
            ..Default::default()
        })
    };
    button(
        column![
            text(name).size(14),
            row![dot(palette.primary), dot(palette.success), dot(palette.warning), dot(palette.danger)].spacing(5),
        ]
        .spacing(8),
    )
    .width(Fill)
    .padding([10, 12])
    .style(move |theme: &Theme, status| {
        let p = theme.extended_palette();
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(palette.background.into()),
            text_color: palette.text,
            border: Border {
                radius: 6.0.into(),
                width: if selected { 3.0 } else { 1.0 },
                color: if selected || hovered { p.primary.base.color } else { p.background.strongest.color },
            },
            ..Default::default()
        }
    })
    .on_press(Message::SetTheme(name.to_string()))
    .into()
}

fn problem(msg: String) -> Element<'static, Message> {
    text(msg).size(13).style(text::danger).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_test::Simulator;

    /// Only the built-in themes, whatever is installed on this machine.
    fn builtin_themes() -> Themes {
        Themes::load_from(std::path::Path::new("/nonexistent"))
    }

    fn click(settings: &Settings, has_tray: bool, label: &str) -> Vec<Message> {
        let themes = builtin_themes();
        let size = iced::Size::new(1180.0, 800.0);
        let mut sim =
            Simulator::with_size(iced::Settings::default(), size, view(settings, &themes, Mode::None, has_tray));
        sim.click(label).unwrap();
        sim.into_messages().collect()
    }

    #[test]
    fn controls_send_their_message() {
        let s = Settings::default();
        assert!(matches!(&click(&s, true, "Dungeon")[..], [Message::SetTheme(n)] if n == "Dungeon"));
        assert!(matches!(&click(&s, true, "System")[..], [Message::SetTheme(n)] if n == SYSTEM));
        assert!(matches!(click(&s, true, "125 %")[..], [Message::UiScale(1.25)]));
        assert!(matches!(
            click(&s, true, "Keep running in the tray when the window is closed")[..],
            [Message::CloseToTray(false)]
        ));
        assert!(matches!(click(&s, true, "Start hidden in the tray")[..], [Message::StartHidden(true)]));
        assert!(matches!(click(&s, true, "Close")[..], [Message::SettingsClose]));
    }

    #[test]
    fn clicks_inside_the_dialog_do_not_close_it() {
        assert!(click(&Settings::default(), true, "Interface size").is_empty());
    }

    #[test]
    fn tray_options_need_a_tray() {
        assert!(click(&Settings::default(), false, "Start hidden in the tray").is_empty());
    }

    #[test]
    fn clicking_the_backdrop_closes() {
        let (settings, themes) = (Settings::default(), builtin_themes());
        let mut sim = Simulator::new(view(&settings, &themes, Mode::None, true));
        // Not `sim.click(point)`: that clicks the centre of the widget at that point.
        sim.point_at(iced::Point::new(5.0, 5.0));
        sim.simulate(iced_test::simulator::click());
        assert!(matches!(sim.into_messages().collect::<Vec<_>>()[..], [Message::SettingsClose]));
    }
}
