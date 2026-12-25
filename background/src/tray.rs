//! The tray icon and its menu.
use crate::notify::Event;
use ksni::{
    blocking::{Handle, TrayMethods},
    menu::{MenuItem, StandardItem, Submenu},
    Category, ToolTip,
};
use std::sync::mpsc::Sender;

/// Everything the menu says, ready to show.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct View {
    pub uploading: bool,
    pub status: String,
    pub waiting: Vec<String>,
    pub recent: Vec<String>,
    pub problems: Vec<String>,
}

pub struct Tray {
    view: View,
    events: Sender<Event>,
}

/// The icon appears whenever the desktop is able to show it, which can be later than this.
pub fn start(view: View, events: Sender<Event>) -> Result<Handle<Tray>, ksni::Error> {
    Tray { view, events }.assume_sni_available(true).spawn()
}

impl Tray {
    pub fn show(&mut self, view: View) {
        self.view = view;
    }
}

/// Text only. An underscore would otherwise vanish and underline the next letter.
fn line(text: &str) -> MenuItem<Tray> {
    StandardItem { label: text.replace('_', "__"), enabled: false, ..Default::default() }.into()
}

impl ksni::Tray for Tray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "skdrive".into()
    }
    fn title(&self) -> String {
        "SKDrive".into()
    }
    fn category(&self) -> Category {
        Category::SystemServices
    }
    fn icon_name(&self) -> String {
        if self.view.uploading { "send-to-symbolic" } else { "folder-remote-symbolic" }.into()
    }
    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: "SKDrive".into(), description: self.view.status.clone(), ..Default::default() }
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let v = &self.view;
        let mut menu = vec![line(&v.status)];
        menu.extend(v.problems.iter().map(|p| line(p)));
        if !v.waiting.is_empty() {
            menu.push(MenuItem::Separator);
            menu.extend(v.waiting.iter().map(|w| line(w)));
        }
        menu.push(MenuItem::Separator);
        if !v.recent.is_empty() {
            let submenu = v.recent.iter().map(|r| line(r)).collect();
            menu.push(Submenu { label: "Recently finished".into(), submenu, ..Default::default() }.into());
        }
        menu.push(
            StandardItem {
                label: "Quit SKDrive (uploads carry on without notifications)".into(),
                activate: Box::new(|tray: &mut Self, _| drop(tray.events.send(Event::Quit))),
                ..Default::default()
            }
            .into(),
        );
        menu
    }
}
