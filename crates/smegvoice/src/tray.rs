//! System tray icon (StatusNotifierItem via D-Bus).

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, StandardItem, SubMenu};
use ksni::{MenuItem, ToolTip};

use crate::events::{self, AppEvent, TrayAction};

pub struct Tray {
    /// (group, voice name), in display order.
    pub voices: Vec<(String, String)>,
    pub current: Option<String>,
    pub bypass: bool,
    pub mute: bool,
}

fn act(a: TrayAction) {
    events::send(AppEvent::Tray(a));
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "smegvoice".into()
    }
    fn title(&self) -> String {
        "SmegVoice".into()
    }
    fn icon_name(&self) -> String {
        "smegvoice".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        // Fallback when the themed icon is not installed.
        vec![crate::icon::tray_pixmap(32)]
    }
    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: format!("SmegVoice — {}", self.current.as_deref().unwrap_or("custom")),
            ..Default::default()
        }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        act(TrayAction::ShowHide);
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        // One submenu per group; consecutive voices of the same group belong together.
        let mut groups: Vec<(String, Vec<MenuItem<Self>>)> = Vec::new();
        for (g, name) in &self.voices {
            if groups.last().is_none_or(|(last, _)| last != g) {
                groups.push((g.clone(), Vec::new()));
            }
            let v = name.clone();
            let item = CheckmarkItem {
                label: name.replace('_', "__"),
                checked: self.current.as_ref() == Some(name),
                activate: Box::new(move |_: &mut Self| act(TrayAction::Voice(v.clone()))),
                ..Default::default()
            };
            groups.last_mut().expect("pushed above").1.push(item.into());
        }
        let voice_menu: Vec<MenuItem<Self>> = groups
            .into_iter()
            .map(|(label, submenu)| SubMenu { label: label.replace('_', "__"), submenu, ..Default::default() }.into())
            .collect();
        vec![
            StandardItem { label: "Show / Hide".into(), activate: Box::new(|_| act(TrayAction::ShowHide)), ..Default::default() }
                .into(),
            MenuItem::Separator,
            SubMenu {
                label: "Voice".into(),
                submenu: voice_menu,
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Bypass".into(),
                checked: self.bypass,
                activate: Box::new(|this: &mut Self| act(TrayAction::Bypass(!this.bypass))),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Mute".into(),
                checked: self.mute,
                activate: Box::new(|this: &mut Self| act(TrayAction::Mute(!this.mute))),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem { label: "Quit".into(), activate: Box::new(|_| act(TrayAction::Quit)), ..Default::default() }
                .into(),
        ]
    }
}

/// Spawns the tray icon. Returns None when no StatusNotifier host is available.
pub fn spawn(tray: Tray) -> Option<Handle<Tray>> {
    tray.assume_sni_available(false).spawn().ok()
}
