//! Native window recovery controls. No command from the page can choose recovery close.

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::SeqCst};

use tauri::{
    AppHandle, Manager, Wry,
    menu::{Menu, MenuItem},
};

pub(crate) const ITEM: &str = "window-recovery";
const TITLE: &str = "Close Too Loud for recovery?";
const MESSAGE: &str = "Unsaved scratch scores in this window will be lost. Check recoverable changes to library projects the next time you open them. To try saving now, cancel and use the ordinary Close action.";
const CLOSE: &str = "Close for Recovery";

const FIRST_PAGE: u8 = 0;
const OWNER: u8 = 1;
const DETACHED: u8 = 2;
const CONFIRMED_CLOSE: u8 = 3;

#[derive(Default)]
pub(crate) struct Recovery {
    authority: AtomicU8,
    dialog: AtomicU64,
    next_dialog: AtomicU64,
}

impl Recovery {
    pub(crate) fn committed_page(&self) {
        let _ = self
            .authority
            .try_update(SeqCst, SeqCst, |page| match page {
                FIRST_PAGE => Some(OWNER),
                OWNER => Some(DETACHED),
                _ => None,
            });
    }

    pub(crate) fn page_lost(&self) {
        self.authority.fetch_max(DETACHED, SeqCst);
    }

    pub(crate) fn detached(&self) -> bool {
        self.authority.load(SeqCst) >= DETACHED
    }

    pub(crate) fn admits_command(&self) -> bool {
        !self.detached()
    }

    pub(crate) fn offer(&self) -> Option<u64> {
        if self.authority.load(SeqCst) == CONFIRMED_CLOSE || self.dialog.load(SeqCst) != 0 {
            return None;
        }
        let token = self.next_dialog.fetch_add(1, SeqCst) + 1;
        self.dialog.store(token, SeqCst);
        Some(token)
    }

    /// The native dialog callbacks, offer and retirement all run on the UI thread.
    pub(crate) fn decide(&self, token: u64, confirm: bool) -> bool {
        if self.dialog.load(SeqCst) != token {
            return false;
        }
        if confirm {
            // Publish the command fence before allowing another dialog or waiting for the Host.
            self.authority.store(CONFIRMED_CLOSE, SeqCst);
        }
        self.dialog.store(0, SeqCst);
        confirm
    }

    pub(crate) fn retire(&self) -> bool {
        self.dialog.swap(0, SeqCst) != 0
    }
}

pub(crate) fn menu(app: &AppHandle<Wry>) -> tauri::Result<Menu<Wry>> {
    let item = MenuItem::with_id(app, ITEM, "Window Recovery…", true, None::<&str>)?;
    #[cfg(target_os = "macos")]
    {
        let menu = Menu::default(app)?;
        if let Some(tauri::menu::MenuItemKind::Submenu(menu_window)) =
            menu.get(tauri::menu::WINDOW_SUBMENU_ID)
        {
            menu_window.append(&item)?;
            return Ok(menu);
        }
        menu.append(&tauri::menu::Submenu::with_items(
            app,
            "Window",
            true,
            &[&item],
        )?)?;
        Ok(menu)
    }
    #[cfg(not(target_os = "macos"))]
    Menu::with_items(
        app,
        &[&tauri::menu::Submenu::with_items(
            app,
            "Window",
            true,
            &[&item],
        )?],
    )
}

#[cfg(target_os = "linux")]
pub(crate) fn watch(app: &AppHandle<Wry>) -> tauri::Result<()> {
    use webkit2gtk::WebViewExt;

    if let Some(window) = app.get_webview_window(super::EDITOR) {
        let app = app.clone();
        window.with_webview(move |webview| {
            webview.inner().connect_web_process_terminated(move |_, _| {
                app.state::<std::sync::Arc<Recovery>>().page_lost();
            });
        })?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn show(app: &AppHandle<Wry>, choice: impl Fn(bool) + 'static) {
    use gtk::prelude::*;

    let parent = app
        .get_webview_window(super::EDITOR)
        .and_then(|window| window.gtk_window().ok());
    let dialog = gtk::MessageDialog::new(
        parent.as_ref(),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        gtk::MessageType::Warning,
        gtk::ButtonsType::None,
        TITLE,
    );
    dialog.set_title(TITLE);
    dialog.format_secondary_text(Some(MESSAGE));
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button(CLOSE, gtk::ResponseType::Accept);
    dialog.set_default_response(gtk::ResponseType::Cancel);
    let answered = std::cell::Cell::new(false);
    dialog.connect_response(move |dialog, response| {
        if answered.replace(true) {
            return;
        }
        // Fence queued commands in the response handler, before closing the dialog.
        choice(response == gtk::ResponseType::Accept);
        if response != gtk::ResponseType::DeleteEvent {
            dialog.hide();
            let dialog = dialog.clone();
            gtk::glib::idle_add_local_once(move || dialog.close());
        }
    });
    dialog.show();
}

#[cfg(target_os = "macos")]
pub(crate) fn show(_: &AppHandle<Wry>, choice: impl Fn(bool) + 'static) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSAlertSecondButtonReturn, NSAlertStyle};
    use objc2_foundation::NSString;

    let Some(main) = MainThreadMarker::new() else {
        choice(false);
        return;
    };
    let dialog = NSAlert::new(main);
    dialog.setAlertStyle(NSAlertStyle::Warning);
    dialog.setMessageText(&NSString::from_str(TITLE));
    dialog.setInformativeText(&NSString::from_str(MESSAGE));
    dialog.addButtonWithTitle(&NSString::from_str("Cancel"));
    dialog.addButtonWithTitle(&NSString::from_str(CLOSE));
    choice(dialog.runModal() == NSAlertSecondButtonReturn);
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn show(_: &AppHandle<Wry>, choice: impl Fn(bool) + 'static) {
    choice(false);
}

pub(crate) fn retire_dialog(app: &AppHandle<Wry>) {
    let recovery = app.state::<std::sync::Arc<Recovery>>();
    if recovery.retire() {
        #[cfg(target_os = "macos")]
        if let Some(main) = objc2::MainThreadMarker::new() {
            objc2_app_kit::NSApplication::sharedApplication(main).abortModal();
        }
    }
}
