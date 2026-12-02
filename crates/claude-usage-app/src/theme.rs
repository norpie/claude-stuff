//! Light or dark from the desktop's colour scheme (the settings portal's
//! `org.freedesktop.appearance color-scheme`, which follows dconf's `org/gnome/desktop/interface`).
//! WebKitGTK ignores GTK's own dark preference for `prefers-color-scheme`, so the app reads the
//! scheme itself and sets the page's `data-theme`.

use gtk::gio;
use gtk::glib::variant::ToVariant;
use gtk::glib::{Variant, VariantTy};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Dark,
    Light,
    /// No preference, or no portal: the page follows `prefers-color-scheme`.
    Default,
}

impl Scheme {
    fn from_portal(v: u32) -> Self {
        match v {
            1 => Scheme::Dark,
            2 => Scheme::Light,
            _ => Scheme::Default,
        }
    }

    /// The page's `--surface` for this scheme, for the window behind it before the page draws.
    pub fn surface(self) -> (u8, u8, u8) {
        match self {
            Scheme::Dark => (0x26, 0x26, 0x24),
            Scheme::Light | Scheme::Default => (0xFA, 0xF9, 0xF5),
        }
    }

    /// The script that puts the scheme on the page.
    pub fn script(self) -> &'static str {
        match self {
            Scheme::Dark => "document.documentElement.dataset.theme = 'dark';",
            Scheme::Light => "document.documentElement.dataset.theme = 'light';",
            Scheme::Default => "delete document.documentElement.dataset.theme;",
        }
    }
}

/// The `u32` inside a reply: `ReadOne` gives `(v)`, the older `Read` `(v)` holding another `v`.
fn uint(v: &Variant) -> Option<u32> {
    if let Some(n) = v.get::<u32>() {
        return Some(n);
    }
    if v.type_() == VariantTy::VARIANT
        && let Some(inner) = v.as_variant()
    {
        return uint(&inner);
    }
    if v.is_container() && v.n_children() == 1 {
        return uint(&v.child_value(0));
    }
    None
}

pub fn session() -> Option<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()
}

pub fn read(conn: &gio::DBusConnection) -> Scheme {
    for method in ["ReadOne", "Read"] {
        let reply = conn.call_sync(
            Some(DEST),
            PATH,
            IFACE,
            method,
            Some(&(NAMESPACE, KEY).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
        );
        if let Some(n) = reply.ok().as_ref().and_then(uint) {
            return Scheme::from_portal(n);
        }
    }
    Scheme::Default
}

/// The scheme from a `SettingChanged (ssv)` signal, when it is the colour scheme.
fn changed(params: &Variant) -> Option<Scheme> {
    if !params.is_container() || params.n_children() != 3 {
        return None;
    }
    let ns = params.child_value(0);
    let key = params.child_value(1);
    if ns.str() != Some(NAMESPACE) || key.str() != Some(KEY) {
        return None;
    }
    uint(&params.child_value(2)).map(Scheme::from_portal)
}

/// Calls `on` with each change of the colour scheme, for the rest of the process.
pub fn watch(conn: &gio::DBusConnection, on: impl Fn(Scheme) + 'static) {
    let sub = conn.subscribe_to_signal(
        Some(DEST),
        Some(IFACE),
        Some("SettingChanged"),
        Some(PATH),
        Some(NAMESPACE),
        gio::DBusSignalFlags::NONE,
        move |s| {
            if let Some(scheme) = changed(s.parameters) {
                on(scheme);
            }
        },
    );
    // Dropping the subscription ends it; it is meant to last as long as the window.
    std::mem::forget(sub);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_of_both_methods() {
        let read_one = (Variant::from_variant(&1u32.to_variant()),).to_variant();
        assert_eq!(uint(&read_one), Some(1));
        let read = (Variant::from_variant(&Variant::from_variant(
            &2u32.to_variant(),
        )),)
            .to_variant();
        assert_eq!(uint(&read), Some(2));
        assert_eq!(uint(&"x".to_variant()), None);
    }

    #[test]
    fn portal_values() {
        assert_eq!(Scheme::from_portal(0), Scheme::Default);
        assert_eq!(Scheme::from_portal(1), Scheme::Dark);
        assert_eq!(Scheme::from_portal(2), Scheme::Light);
        assert_eq!(Scheme::from_portal(7), Scheme::Default);
    }

    #[test]
    fn only_colour_scheme_changes_count() {
        let sig = |ns: &str, key: &str, v: u32| {
            (ns, key, Variant::from_variant(&v.to_variant())).to_variant()
        };
        assert_eq!(changed(&sig(NAMESPACE, KEY, 1)), Some(Scheme::Dark));
        assert_eq!(changed(&sig(NAMESPACE, KEY, 0)), Some(Scheme::Default));
        assert_eq!(changed(&sig(NAMESPACE, "accent-color", 1)), None);
        assert_eq!(changed(&sig("org.gnome.desktop.interface", KEY, 1)), None);
    }
}
