//! Управление параметрами окна Windows и системные функции:
//! позиция/мониторы, стили окна, автозапуск, единственный экземпляр.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, WS_BORDER, WS_CAPTION,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{HSTRING, w};

/// Получить HWND окна eframe.
pub fn hwnd_of(frame: &eframe::Frame) -> Option<HWND> {
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Прямоугольник окна в физических пикселях: (x, y, ширина, высота).
/// Позиция курсора в физических пикселях экрана.
pub fn cursor_pos() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some((p.x, p.y))
}

pub fn window_rect(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
    Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
}

/// Поднять окно поверх остальных topmost-окон, не забирая фокус.
pub fn raise_topmost(hwnd: HWND) {
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };
}

pub fn move_window(hwnd: HWND, x: i32, y: i32) {
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Если окно оказалось вне всех мониторов (отключили монитор, сменили разрешение) —
/// вернуть его в угол основного монитора. Возвращает новую позицию, если двигали.
pub fn ensure_on_screen(hwnd: HWND) -> Option<(i32, i32)> {
    let (x, y, w, h) = window_rect(hwnd)?;
    // Проверяем центр и левый верхний угол «ручки» — чтобы окно можно было увидеть и схватить.
    let center = POINT {
        x: x + w / 2,
        y: y + h / 2,
    };
    let corner = POINT { x: x + 8, y: y + 8 };
    let visible = unsafe {
        !MonitorFromPoint(center, MONITOR_DEFAULTTONULL).is_invalid()
            && !MonitorFromPoint(corner, MONITOR_DEFAULTTONULL).is_invalid()
    };
    if visible {
        return None;
    }
    let (nx, ny) = primary_work_origin();
    move_window(hwnd, nx + 24, ny + 24);
    Some((nx + 24, ny + 24))
}

fn primary_work_origin() -> (i32, i32) {
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            (info.rcWork.left, info.rcWork.top)
        } else {
            (0, 0)
        }
    }
}

/// Сделать окно «инструментальным»: не в Alt+Tab и не забирает фокус у игры при клике.
/// Кроме того, убрать стили заголовка: winit оставляет WS_CAPTION/WS_SYSMENU даже у окна
/// без рамки (рамку он прячет в WM_NCCALCSIZE), и Windows 11 рисует поверх оверлея тонкую
/// рамку и «призрачную» кнопку закрытия при наведении.
/// winit перезаписывает стили при каждой смене флагов окна (например, сквозного режима),
/// поэтому функция идемпотентна и вызывается каждый кадр (пишет, только если что-то не так).
pub fn apply_overlay_styles(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want_ex = ex | (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) as isize;
        let st = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let frame = (WS_CAPTION | WS_SYSMENU | WS_BORDER | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0 as isize;
        let want_st = (st & !frame) | WS_POPUP.0 as isize;
        if want_ex == ex && want_st == st {
            return;
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want_ex);
        SetWindowLongPtrW(hwnd, GWL_STYLE, want_st);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        // Windows 11: без системной рамки окна (на Windows 10 атрибут не поддерживается — не страшно).
        let none = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &none as *const u32 as *const std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// Захватить системный мьютекс. `None` — приложение уже запущено.
pub fn single_instance() -> Option<HANDLE> {
    unsafe {
        let h = CreateMutexW(None, true, w!("Local\\obs-discord-mic-hud-single-instance")).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return None;
        }
        Some(h)
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "OBS Discord Mic HUD";

/// Включить/выключить автозапуск (HKCU\...\Run — права администратора не нужны).
pub fn set_autostart(enable: bool) -> anyhow::Result<()> {
    let key = HSTRING::from(RUN_KEY);
    let name = HSTRING::from(RUN_VALUE);
    unsafe {
        if enable {
            let exe = std::env::current_exe()?;
            let cmd = format!("\"{}\" --autostart", exe.display());
            let data: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            let err = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                REG_SZ.0,
                Some(data.as_ptr() as *const _),
                (data.len() * 2) as u32,
            );
            if err != ERROR_SUCCESS {
                anyhow::bail!("RegSetKeyValueW: {err:?}");
            }
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name);
        }
    }
    Ok(())
}

/// Включён ли автозапуск именно для текущего exe.
pub fn autostart_enabled() -> bool {
    let key = HSTRING::from(RUN_KEY);
    let name = HSTRING::from(RUN_VALUE);
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    if err != ERROR_SUCCESS {
        return false;
    }
    let value = String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]);
    std::env::current_exe()
        .map(|e| value.contains(&*e.to_string_lossy()))
        .unwrap_or(false)
}

/// Открыть папку в Проводнике.
pub fn open_folder(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}
