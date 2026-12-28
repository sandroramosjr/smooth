//! Fork-specific shell actions isolated here to keep diffs against upstream minimal.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::input::Grab;
use crate::overlay::Slot;
use crate::state::{Act, State, What};
use crate::surface::{Place, Poke, STEP};
use crate::views::topic;
use crate::win::{self, Button};
use smooth_core::config::Island;
use smooth_core::media_match::{media_app, media_tray, media_window, MediaApp, MediaTray, MediaWin};
use smooth_platform::{desktop_peek, tray, util, wins};

impl App {
    /// Toggle desktop via `EnumWindows` (keeping Smooth's bar visible) or close an open wallpaper panel.
    pub fn toggle_desktop(&mut self, monitor: isize) {
        self.cancel(Tick::Peek);
        let was_peeking = std::mem::take(&mut self.peeking);
        if self.is_open(&What::Widget(Island::Wallpaper), monitor) && !self.soft {
            if was_peeking {
                desktop_peek::peek_desktop(false, None);
            }
            self.close(true);
        } else {
            self.close(false);
            desktop_peek::toggle_desktop(was_peeking);
            for s in &self.screens {
                s.raise();
            }
        }
    }

    /// Manage hover peek timer when the pointer enters or leaves the wallpaper island.
    pub fn on_wallpaper_hover(&mut self, was: Option<(isize, Slot, Option<Place>)>, hit: Option<(isize, Slot, Option<Place>)>) {
        let on_wall = |h: Option<(isize, Slot, Option<Place>)>| matches!(h, Some((_, Slot::Bar(Island::Wallpaper), Some(_))));
        if !on_wall(hit) {
            self.stop_peek();
        } else if !on_wall(was) && matches!(self.grab, Grab::None) && self.shown.menu.is_none() && self.panel() != Some(&What::Widget(Island::Wallpaper)) {
            let calling = self.revealed.is_some() && self.screens.iter().any(|s| self.at_edge(s));
            self.later(Tick::Peek, if calling { 650 } else { 350 });
        }
    }

    /// Start long-press timer when pressing the wallpaper island, or end peek on non-left click.
    pub fn on_wallpaper_press(&mut self, slot: Slot, button: Button) {
        if slot == Slot::Bar(Island::Wallpaper) {
            self.cancel(Tick::Peek);
            if button == Button::Left {
                self.later(Tick::WallpaperHold, 400);
            } else {
                self.stop_peek();
            }
        }
    }

    pub fn start_peek(&mut self) {
        let Some((win, Slot::Bar(Island::Wallpaper), Some(_))) = self.hover else { return };
        if matches!(self.grab, Grab::None) && self.shown.menu.is_none() && self.panel() != Some(&What::Widget(Island::Wallpaper)) && !self.peeking {
            let show = self.index(win).map(|n| self.screens[n].show);
            self.peeking = desktop_peek::peek_desktop(true, show);
        }
    }

    pub fn stop_peek(&mut self) {
        self.cancel(Tick::Peek);
        if std::mem::take(&mut self.peeking) {
            desktop_peek::peek_desktop(false, None);
        }
    }

    /// Long-pressing the wallpaper island opens the wallpaper gallery instead of toggling the desktop.
    pub fn hold_wallpaper(&mut self) {
        let Grab::Press { win, slot: Slot::Bar(Island::Wallpaper), place, button: Button::Left, x, y, .. } = self.grab else { return };
        let Some(n) = self.index(win) else { return };
        let Some((_, from)) = self.screens[n].spot(Slot::Bar(Island::Wallpaper), place) else { return };
        let monitor = self.screens[n].m.id;
        self.stop_peek();
        self.grab = Grab::None;
        win::capture(None);
        self.squeeze(n, Slot::Bar(Island::Wallpaper), false);
        self.feel(n, Slot::Bar(Island::Wallpaper), place, None);
        self.act(Act::Toggle(What::Widget(Island::Wallpaper)), At { monitor, slot: Slot::Bar(Island::Wallpaper), from, x, y });
    }

    /// Close a window straight from the Alt+Tab switcher and drop its tile at once.
    pub fn close_in_switcher(&mut self, h: isize) {
        wins::close_window(h);
        self.st.wins.retain(|x| x.hwnd != h);
        crate::views::switcher::drop_window(&mut self.st.switch, &mut self.switch_all, &mut self.st.selected, h);
        self.dirty |= topic::ALL;
        self.after(Tick::Windows, 150);
    }

    /// Bring the window playing the current media session forward, including players minimized to the
    /// system tray (restored via their installed app shortcut or tray icon).
    pub fn focus_media(&mut self) {
        let Some(t) = self.st.track.clone() else { return };
        if t.app.is_empty() {
            return;
        }
        let app_candidates: Vec<MediaApp> = self.st.apps.iter().map(|a| MediaApp { id: &a.id, name: &a.name, target: &a.target }).collect();
        let matched_app_idx = media_app(&t.app, &app_candidates);
        let target_exe = matched_app_idx.map_or("", |i| self.st.apps[i].target.as_str()).to_string();

        let pick = |st: &State| {
            let candidates: Vec<MediaWin> = st
                .wins
                .iter()
                .filter(|w| wins::exists(w.hwnd))
                .map(|w| MediaWin { hwnd: w.hwnd, task: st.owner.get(&w.hwnd).map_or("", String::as_str), aumid: &w.aumid, exe: &w.exe, title: &w.title })
                .collect();
            media_window(&t.app, &t.title, &t.artist, &target_exe, &candidates, st.active)
        };
        let hwnd = pick(&self.st).or_else(|| {
            self.windows();
            pick(&self.st)
        });
        if let Some(h) = hwnd {
            let owner = self.st.owner.get(&h).cloned();
            self.close(false);
            if let Some(id) = owner {
                self.poke(&id, Poke::Hop(STEP));
            }
            wins::activate(h);
            return;
        }

        // Player has no visible window (commonly minimized to the system tray, e.g. Spotify).
        // First inspect running tray icons to discover its exact executable path if available.
        let tray_exes: Vec<String> = self.st.tray.iter().map(|i| util::process_path(tray::owner_pid(i)).unwrap_or_default()).collect();
        let tray_candidates: Vec<MediaTray> = self.st.tray.iter().zip(&tray_exes).map(|(i, exe)| MediaTray { exe, tip: &i.tip }).collect();
        let matched_tray = media_tray(&t.app, &tray_candidates);

        let app_idx = matched_app_idx.or_else(|| {
            let exe = matched_tray.map(|i| tray_exes[i].as_str()).filter(|e| !e.is_empty())?;
            let apps: Vec<MediaApp> = self.st.apps.iter().map(|a| MediaApp { id: &a.id, name: &a.name, target: &a.target }).collect();
            media_app(exe, &apps)
        });

        let at = At { monitor: self.st.main, slot: Slot::Pop, from: smooth_core::Rect::default(), x: 0.0, y: 0.0 };
        if let Some(idx) = app_idx {
            let id = self.st.apps[idx].id.clone();
            self.act(Act::Launch(id), at);
        } else if let Some(idx) = matched_tray {
            let exe = tray_exes[idx].clone();
            if !exe.is_empty() {
                self.act(Act::Launch(exe), at);
            } else if let Some(icon) = self.st.tray.get(idx).cloned() {
                self.close(false);
                let (x, y) = self.pointer();
                let place = windows::Win32::Foundation::RECT { left: x, top: y, right: x + 1, bottom: y + 1 };
                tray::click(&icon, tray::Click::Double, x, y, place);
            }
        }
    }
}
