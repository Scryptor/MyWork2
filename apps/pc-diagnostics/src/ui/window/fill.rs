//! Отдельное окно без рамки занимает монитор основной формы. Оно не
//! забирает фокус, поэтому Esc и смена приложения обрабатываются как обычно.
use super::*;

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CLOSE | WM_LBUTTONUP | WM_RBUTTONUP => queue(Input::EndFill),
            WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
            WM_SETCURSOR => {
                SetCursor(null_mut());
                1
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if !dc.is_null() {
                    SetDCBrushColor(
                        dc,
                        paint::rgb(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32),
                    );
                    FillRect(dc, &ps.rcPaint, GetStockObject(DC_BRUSH));
                }
                EndPaint(hwnd, &ps);
                0
            }
            WM_ERASEBKGND => 1,
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

pub(super) struct Surface(HWND);
impl Surface {
    pub(super) fn show(owner: HWND, fill: Fill) -> Option<Self> {
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: w!("MyWorkDiagnosticsFill"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            ) == 0
            {
                return None;
            }
            let bounds = monitor.rcMonitor;
            let surface = Self(CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                w!("Заливка экрана"),
                WS_POPUP,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                owner,
                null_mut(),
                class.hInstance,
                null(),
            ));
            if surface.0.is_null() {
                return None;
            }
            SetWindowLongPtrW(surface.0, GWLP_USERDATA, fill.rgb() as isize);
            if SetWindowPos(
                surface.0,
                HWND_TOPMOST,
                bounds.left,
                bounds.top,
                bounds.right - bounds.left,
                bounds.bottom - bounds.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            ) == 0
            {
                return None;
            }
            SetCursor(null_mut());
            Some(surface)
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                DestroyWindow(self.0);
            }
            SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
        }
    }
}
