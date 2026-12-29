//! The tray application, which keeps a slideshow going without the main window. It's a process of its
//! own; the two only share the database.

use std::error::Error;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use windows::Win32::Foundation::WAIT_TIMEOUT;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, GetMessageW, IsIconic, MSG, SW_RESTORE, SetForegroundWindow, SetTimer, ShowWindow,
    TranslateMessage,
};
use windows::core::{HSTRING, w};

use crate::slideshow::{Shown, Slideshow};
use crate::store::Store;
use crate::wallpaper::{self, Desktop};

const CHECK_INTERVAL: Duration = Duration::from_secs(1);

struct Tray {
    store: Store,
    database: PathBuf,
    slideshow: Slideshow,
    shown: Shown,
    last_change: Instant,
    items: Items,
    _icon: TrayIcon,
}

struct Items {
    next: MenuItem,
    pause: MenuItem,
    open: MenuItem,
    starts_with_windows: CheckMenuItem,
    stop: MenuItem,
}

/// Runs until the slideshow is stopped, here or in the main window.
pub fn run(store: Store, database: PathBuf) -> Result<(), Box<dyn Error>> {
    // Held until this process ends. The one before may just be stopping, so give it a moment.
    let only_one = unsafe { CreateMutexW(None, false, w!("Image Sorter Slideshow"))? };
    if unsafe { WaitForSingleObject(only_one, 3000) } == WAIT_TIMEOUT {
        return Ok(());
    }

    let Some(slideshow) = store.slideshow()? else {
        return wallpaper::set_starts_with_windows(false, &database);
    };

    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };

    let (items, icon) = build_menu(&slideshow)?;
    let mut tray = Tray {
        store,
        database,
        slideshow,
        shown: Shown::default(),
        last_change: Instant::now(),
        items,
        _icon: icon,
    };
    tray.begin()?;

    unsafe { SetTimer(None, 0, CHECK_INTERVAL.as_millis() as u32, None) };

    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            tray.click(&event)?;
        }
        if !tray.check()? {
            break;
        }
    }

    wallpaper::set_starts_with_windows(false, &tray.database)
}

fn build_menu(slideshow: &Slideshow) -> Result<(Items, TrayIcon), Box<dyn Error>> {
    let items = Items {
        next: MenuItem::new("Next", true, None),
        pause: MenuItem::new("Pause", true, None),
        open: MenuItem::new("Open Image Sorter", true, None),
        starts_with_windows: CheckMenuItem::new("Start with Windows", true, slideshow.starts_with_windows, None),
        stop: MenuItem::new("Stop slideshow", true, None),
    };
    let menu = Menu::with_items(&[
        &items.next,
        &items.pause,
        &PredefinedMenuItem::separator(),
        &items.open,
        &items.starts_with_windows,
        &PredefinedMenuItem::separator(),
        &items.stop,
    ])?;

    let image = crate::icon()?;
    let icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(Icon::from_rgba(image.rgba, image.width, image.height)?)
        .with_tooltip("Image Sorter slideshow")
        .build()?;

    Ok((items, icon))
}

impl Tray {
    /// Takes up `self.slideshow`, which was just read from the database.
    fn begin(&mut self) -> Result<(), Box<dyn Error>> {
        self.show_pause();
        self.items
            .starts_with_windows
            .set_checked(self.slideshow.starts_with_windows);
        wallpaper::set_starts_with_windows(self.slideshow.starts_with_windows, &self.database)?;

        if !self.slideshow.is_paused {
            self.show_next()?;
        }

        Ok(())
    }

    /// Follows what the main window did, and changes the images when it's time. `false` once stopped.
    fn check(&mut self) -> Result<bool, Box<dyn Error>> {
        match self.store.running_slideshow()? {
            None => return Ok(false),
            Some(id) if id != self.slideshow.id => {
                let Some(slideshow) = self.store.slideshow()? else {
                    return Ok(false);
                };
                self.slideshow = slideshow;
                self.shown = Shown::default();
                self.begin()?;
            }
            Some(_) => {}
        }

        let interval = self.slideshow.interval(&self.shown);
        let elapsed = self.last_change.elapsed();
        if !self.slideshow.is_paused && elapsed >= interval {
            self.show_next()?;
            // The checks are never exactly on time. Counting from when it was due keeps that from adding
            // up, except after the computer was asleep.
            if elapsed < interval + 2 * CHECK_INTERVAL {
                self.last_change -= elapsed - interval;
            }
        }

        Ok(true)
    }

    fn click(&mut self, event: &MenuEvent) -> Result<(), Box<dyn Error>> {
        let items = &self.items;

        if event.id == items.next.id() {
            self.show_next()?;
        } else if event.id == items.pause.id() {
            self.slideshow.is_paused = !self.slideshow.is_paused;
            self.last_change = Instant::now();
            self.show_pause();
            self.store.save_slideshow_options(&self.slideshow)?;
        } else if event.id == items.open.id() {
            self.open_main_window()?;
        } else if event.id == items.starts_with_windows.id() {
            self.slideshow.starts_with_windows = items.starts_with_windows.is_checked();
            wallpaper::set_starts_with_windows(self.slideshow.starts_with_windows, &self.database)?;
            self.store.save_slideshow_options(&self.slideshow)?;
        } else if event.id == items.stop.id() {
            self.store.stop_slideshow()?;
        }

        Ok(())
    }

    fn show_next(&mut self) -> Result<(), Box<dyn Error>> {
        self.last_change = Instant::now();

        // Explorer restarting, or a drive that isn't there yet, is no reason to give up: the next
        // change tries again.
        let Ok(desktop) = Desktop::now() else { return Ok(()) };
        let change = self
            .slideshow
            .advance(&mut self.shown, desktop.monitors.len(), |image| image.is_file());
        let _ = desktop.show(&change.images);

        self.store
            .save_slideshow_progress(&self.slideshow, change.is_reshuffled)?;

        Ok(())
    }

    fn show_pause(&self) {
        let is_paused = self.slideshow.is_paused;
        self.items.pause.set_text(if is_paused { "Resume" } else { "Pause" });
    }

    fn open_main_window(&self) -> Result<(), Box<dyn Error>> {
        // "Window Class" is what winit calls its windows. A folder window can have the same title.
        match unsafe { FindWindowW(w!("Window Class"), &HSTRING::from(crate::NAME)) } {
            Ok(window) => unsafe {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindow(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(window);
            },
            Err(_) => {
                Command::new(std::env::current_exe()?).arg(&self.database).spawn()?;
            }
        }

        Ok(())
    }
}
