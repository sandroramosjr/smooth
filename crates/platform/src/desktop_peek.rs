//! Fork-specific desktop peek (DWM live preview on hover) and desktop toggle
//! (process-safe `EnumWindows` minimize/restore that keeps Smooth's bar visible).
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::*;

type ActivateLivePreview = unsafe extern "system" fn(i32, HWND, HWND, u32, usize) -> HRESULT;

const PEEK_DESKTOP: u32 = 1;
const PEEK_WINDOW: u32 = 3;

static LAST_PEEK_KIND: AtomicU32 = AtomicU32::new(0);

fn live_preview_fn() -> Option<ActivateLivePreview> {
    static FN: OnceLock<Option<ActivateLivePreview>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let dll = LoadLibraryW(w!("dwmapi.dll")).ok()?;
        let proc = GetProcAddress(dll, PCSTR(std::ptr::without_provenance(113)));
        // SAFETY: `FARPROC` and `ActivateLivePreview` are both non-null `extern "system"` fn pointers.
        std::mem::transmute::<Option<unsafe extern "system" fn() -> isize>, Option<ActivateLivePreview>>(proc)
    })
}

/// Peek at the desktop while hovering (`DwmpActivateLivePreview`, ordinal 113 in `dwmapi.dll`),
/// leaving window states and keyboard focus untouched when turned off again.
/// `keep_topmost` is Smooth's bar HWND so DWM keeps it anchored above the live preview layer.
pub fn peek_desktop(on: bool, keep_topmost: Option<isize>) -> bool {
    let Some(f) = live_preview_fn() else {
        return false;
    };
    unsafe {
        let shell = GetShellWindow();
        let exclude = if shell.is_invalid() { GetDesktopWindow() } else { shell };
        let top = if on { keep_topmost.map(crate::util::hwnd).unwrap_or_default() } else { HWND::default() };
        let ok = f(i32::from(on), exclude, top, PEEK_DESKTOP, 0).is_ok() || (!top.is_invalid() && f(i32::from(on), exclude, HWND::default(), PEEK_DESKTOP, 0).is_ok());
        if ok {
            LAST_PEEK_KIND.store(if on { PEEK_DESKTOP } else { 0 }, Ordering::Relaxed);
        }
        ok
    }
}

/// Unified DWM Live Preview for both Desktop Peek (`Some((0, above))`), Window Peek
/// (`Some((hwnd, above))`), and ending any active peek (`None`).
pub fn peek(target: Option<(isize, isize)>) -> bool {
    let Some((window, above)) = target else {
        let Some(f) = live_preview_fn() else {
            return false;
        };
        let last = LAST_PEEK_KIND.swap(0, Ordering::Relaxed);
        let order = if last == PEEK_WINDOW { [PEEK_WINDOW, PEEK_DESKTOP] } else { [PEEK_DESKTOP, PEEK_WINDOW] };
        unsafe {
            let shell = GetShellWindow();
            let desktop = if shell.is_invalid() { GetDesktopWindow() } else { shell };
            for kind in order {
                let target_hwnd = if kind == PEEK_DESKTOP { desktop } else { HWND::default() };
                if f(0, target_hwnd, HWND::default(), kind, 0).is_ok() {
                    return true;
                }
            }
            return false;
        }
    };
    if window == 0 {
        return peek_desktop(true, (above != 0).then_some(above));
    }
    let Some(f) = live_preview_fn() else {
        return false;
    };
    unsafe {
        let w = crate::util::hwnd(window);
        if !IsWindow(Some(w)).as_bool() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == 0 || pid == GetCurrentProcessId() {
            return false;
        }
        let top = if above != 0 { crate::util::hwnd(above) } else { HWND::default() };
        for kind in [PEEK_WINDOW, PEEK_DESKTOP] {
            if f(1, w, top, kind, 0).is_ok() || (!top.is_invalid() && f(1, w, HWND::default(), kind, 0).is_ok()) {
                LAST_PEEK_KIND.store(kind, Ordering::Relaxed);
                return true;
            }
        }
        false
    }
}

/// Whether `h` lives on a different virtual desktop. Unlike raw `DWMWA_CLOAKED`, this does not
/// falsely exclude minimized Store/UWP windows on the current desktop.
pub fn on_other_desktop(h: isize) -> bool {
    unsafe {
        let w = crate::util::hwnd(h);
        if !window_cloaked(w) {
            return false;
        }
        let vdm: Result<IVirtualDesktopManager> = CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER);
        match vdm.and_then(|m| m.IsWindowOnCurrentVirtualDesktop(w)) {
            Ok(on_current) => !on_current.as_bool(),
            Err(_) => !IsIconic(w).as_bool(),
        }
    }
}

#[derive(Default)]
struct DesktopToggle {
    /// HWNDs targeted on the last "show desktop" click, in Z-order (front to back).
    minimized: Vec<isize>,
    /// Subset of `minimized` that remained unminimized right after the pass (e.g. elevated windows).
    stubborn: Vec<isize>,
}

#[derive(Debug, PartialEq, Eq)]
enum ToggleAction {
    /// Minimize these windows (front to back).
    Minimize(Vec<isize>),
    /// Restore these windows (back to front, so the originally frontmost ends up on top).
    Restore(Vec<isize>),
    Nothing,
}

impl DesktopToggle {
    fn decide(&mut self, visible_now: &[isize], still_minimized: impl Fn(isize) -> bool) -> ToggleAction {
        self.minimized.retain(|&h| still_minimized(h));
        self.stubborn.retain(|&h| visible_now.contains(&h));
        let actionable = visible_now.iter().any(|h| !self.stubborn.contains(h));
        if !self.minimized.is_empty() && !actionable {
            let mut to_restore = std::mem::take(&mut self.minimized);
            self.stubborn.clear();
            to_restore.reverse();
            ToggleAction::Restore(to_restore)
        } else if actionable {
            self.minimized.clear();
            self.stubborn.clear();
            ToggleAction::Minimize(visible_now.to_vec())
        } else {
            self.stubborn.clear();
            ToggleAction::Nothing
        }
    }

    fn record_minimized(&mut self, attempted: Vec<isize>, still_visible: impl Fn(isize) -> bool) {
        self.stubborn = attempted.iter().copied().filter(|&h| still_visible(h)).collect();
        self.minimized = attempted;
    }
}

fn is_system_desktop_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "Shell_InputSwitchTopLevelWindow"
            | "ForegroundStaging"
            | "MultitaskingViewFrame"
            | "EdgeUiInputTopWndClass"
            | "NativeHWNDHost"
    )
}

unsafe fn window_cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as _, size_of::<u32>() as u32);
    v != 0
}

unsafe fn is_toggleable_user_window(h: HWND, own_pid: u32, shell_wnd: HWND, desktop_wnd: HWND) -> bool {
    if h.is_invalid() || h == shell_wnd || h == desktop_wnd {
        return false;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid == 0 || pid == own_pid {
        return false;
    }
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
        return false;
    }
    let style = WINDOW_STYLE(GetWindowLongW(h, GWL_STYLE) as u32);
    if style.contains(WS_CHILD) {
        return false;
    }
    let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
    if ex.contains(WS_EX_TRANSPARENT | WS_EX_LAYERED) {
        return false;
    }
    let forced = ex.contains(WS_EX_APPWINDOW);
    if !forced && (ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())) {
        return false;
    }
    if window_cloaked(h) || !GetPropW(h, w!("ITaskList_Deleted")).is_invalid() || GetWindowTextLengthW(h) == 0 {
        return false;
    }
    let mut rc = RECT::default();
    if GetWindowRect(h, &mut rc).is_err() || rc.right <= rc.left || rc.bottom <= rc.top {
        return false;
    }
    let mut buf = [0u16; 128];
    let n = GetClassNameW(h, &mut buf);
    let cls = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    !is_system_desktop_class(&cls)
}

unsafe fn visible_user_windows() -> Vec<isize> {
    struct Collect {
        own_pid: u32,
        shell: HWND,
        desktop: HWND,
        out: Vec<isize>,
    }
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let c = &mut *(l.0 as *mut Collect);
        if is_toggleable_user_window(h, c.own_pid, c.shell, c.desktop) {
            c.out.push(crate::util::id(h));
        }
        true.into()
    }
    let mut c = Collect { own_pid: GetCurrentProcessId(), shell: GetShellWindow(), desktop: GetDesktopWindow(), out: Vec::with_capacity(32) };
    let _ = EnumWindows(Some(cb), LPARAM(&mut c as *mut _ as isize));
    c.out
}

unsafe fn is_still_minimized(h: isize) -> bool {
    let w = crate::util::hwnd(h);
    IsWindow(Some(w)).as_bool() && IsWindowVisible(w).as_bool() && IsIconic(w).as_bool() && !window_cloaked(w)
}

unsafe fn is_still_unminimized(h: isize) -> bool {
    let w = crate::util::hwnd(h);
    IsWindow(Some(w)).as_bool() && IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() && !window_cloaked(w)
}

unsafe fn minimize_user_window(h: isize) {
    let w = crate::util::hwnd(h);
    if !IsWindow(Some(w)).as_bool() || IsIconic(w).as_bool() {
        return;
    }
    if !ShowWindowAsync(w, SW_MINIMIZE).as_bool() {
        let _ = PostMessageW(Some(w), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
    }
}

unsafe fn restore_user_window(h: isize) {
    let w = crate::util::hwnd(h);
    if !IsWindow(Some(w)).as_bool() || !IsIconic(w).as_bool() {
        return;
    }
    if !ShowWindowAsync(w, SW_RESTORE).as_bool() {
        crate::util::foreground(w);
        SwitchToThisWindow(w, true);
    }
}

fn run_toggle_desktop(state: &mut DesktopToggle, end_peek: bool) {
    unsafe {
        let visible = visible_user_windows();
        match state.decide(&visible, |h| is_still_minimized(h)) {
            ToggleAction::Minimize(targets) => {
                for &h in &targets {
                    minimize_user_window(h);
                }
                // Wait briefly so normal windows enter the iconic state before classifying stubborn ones
                // and before turning off hover peek (avoids a flash of windows reappearing).
                let deadline = Instant::now() + Duration::from_millis(150);
                let min_wait = if end_peek { Instant::now() + Duration::from_millis(35) } else { Instant::now() };
                loop {
                    let all_done = targets.iter().all(|&h| !is_still_unminimized(h));
                    let now = Instant::now();
                    if (all_done && now >= min_wait) || now >= deadline {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                state.record_minimized(targets, |h| is_still_unminimized(h));
                if end_peek {
                    peek_desktop(false, None);
                }
            }
            ToggleAction::Restore(targets) => {
                if end_peek {
                    peek_desktop(false, None);
                }
                for &h in &targets {
                    restore_user_window(h);
                }
                if let Some(&top) = targets.last() {
                    if IsWindow(Some(crate::util::hwnd(top))).as_bool() {
                        crate::wins::front(top);
                    }
                }
            }
            ToggleAction::Nothing => {
                if end_peek {
                    peek_desktop(false, None);
                }
            }
        }
    }
}

/// Show the desktop by minimizing user windows (excluding Smooth's own process and system shell
/// windows), or restore previously minimized windows on the next click.
pub fn toggle_desktop(end_peek: bool) {
    static WORKER: OnceLock<Sender<bool>> = OnceLock::new();
    let tx = WORKER.get_or_init(|| {
        let (tx, rx) = channel::<bool>();
        crate::util::thread("desktop", move || {
            let mut state = DesktopToggle::default();
            for end_peek in rx {
                run_toggle_desktop(&mut state, end_peek);
            }
        });
        tx
    });
    let _ = tx.send(end_peek);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_toggle_restores_in_reverse_z_order() {
        let mut t = DesktopToggle::default();
        assert_eq!(t.decide(&[10, 20, 30], |_| false), ToggleAction::Minimize(vec![10, 20, 30]));
        t.record_minimized(vec![10, 20, 30], |_| false);
        assert_eq!(t.decide(&[], |h| [10, 20, 30].contains(&h)), ToggleAction::Restore(vec![30, 20, 10]));
        assert_eq!(t.decide(&[], |_| false), ToggleAction::Nothing);
    }

    #[test]
    fn desktop_toggle_survives_manually_closed_windows() {
        let mut t = DesktopToggle::default();
        assert_eq!(t.decide(&[1, 2, 3], |_| false), ToggleAction::Minimize(vec![1, 2, 3]));
        t.record_minimized(vec![1, 2, 3], |_| false);
        assert_eq!(t.decide(&[], |h| h == 1 || h == 3), ToggleAction::Restore(vec![3, 1]));

        assert_eq!(t.decide(&[1, 3], |_| false), ToggleAction::Minimize(vec![1, 3]));
        t.record_minimized(vec![1, 3], |_| false);
        assert_eq!(t.decide(&[99], |_| false), ToggleAction::Minimize(vec![99]));
        t.record_minimized(vec![99], |_| false);
        assert_eq!(t.decide(&[], |_| false), ToggleAction::Nothing);
        assert_eq!(t.decide(&[42], |_| false), ToggleAction::Minimize(vec![42]));
    }

    #[test]
    fn desktop_toggle_minimizes_when_user_opens_or_restores_window() {
        let mut t = DesktopToggle::default();
        assert_eq!(t.decide(&[1, 2], |_| false), ToggleAction::Minimize(vec![1, 2]));
        t.record_minimized(vec![1, 2], |_| false);
        assert_eq!(t.decide(&[1], |h| h == 2), ToggleAction::Minimize(vec![1]));
    }

    #[test]
    fn desktop_toggle_handles_stubborn_and_slow_windows() {
        let mut t = DesktopToggle::default();
        assert_eq!(t.decide(&[1, 2], |_| false), ToggleAction::Minimize(vec![1, 2]));
        t.record_minimized(vec![1, 2], |h| h == 2);
        assert_eq!(t.decide(&[2], |h| h == 1), ToggleAction::Restore(vec![1]));

        assert_eq!(t.decide(&[1, 2], |_| false), ToggleAction::Minimize(vec![1, 2]));
        t.record_minimized(vec![1, 2], |h| h == 2);
        assert_eq!(t.decide(&[], |h| h == 1 || h == 2), ToggleAction::Restore(vec![2, 1]));
    }

    #[test]
    fn desktop_toggle_filters_system_classes_but_not_explorer_windows() {
        for cls in ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Windows.UI.Core.CoreWindow"] {
            assert!(is_system_desktop_class(cls), "{cls}");
        }
        for cls in ["CabinetWClass", "Chrome_WidgetWin_1", "ApplicationFrameWindow", "Notepad"] {
            assert!(!is_system_desktop_class(cls), "{cls}");
        }
    }
}
