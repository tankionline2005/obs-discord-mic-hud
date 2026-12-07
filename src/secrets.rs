//! Безопасное хранение секретов в Windows Credential Manager
//! (Панель управления → Диспетчер учётных данных → Учётные данные Windows).
//!
//! Данные шифруются Windows (DPAPI) и привязаны к учётной записи пользователя.
//! Значения никогда не пишутся в логи.

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::core::{HSTRING, PWSTR};

const PREFIX: &str = "obs-discord-mic-hud";
/// Ограничение Credential Manager на размер blob для generic-записей.
const MAX_BLOB: usize = 5 * 512;

/// Известные ключи секретов приложения.
pub mod keys {
    pub const DISCORD_CLIENT_SECRET: &str = "discord-client-secret";
    pub const DISCORD_TOKEN: &str = "discord-token";
    pub const OBS_PASSWORD: &str = "obs-password";
}

fn target(key: &str) -> HSTRING {
    HSTRING::from(format!("{PREFIX}/{key}"))
}

/// Сохранить секрет (перезаписывает существующий).
pub fn store(key: &str, value: &str) -> Result<()> {
    let blob = value.as_bytes();
    if blob.len() > MAX_BLOB {
        bail!("секрет '{key}' слишком большой ({} байт)", blob.len());
    }
    let mut target_w: Vec<u16> = format!("{PREFIX}/{key}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut user_w: Vec<u16> = PREFIX.encode_utf16().chain(std::iter::once(0)).collect();
    let mut blob = blob.to_vec();

    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target_w.as_mut_ptr()),
        UserName: PWSTR(user_w.as_mut_ptr()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&cred, 0) }.with_context(|| format!("не удалось сохранить секрет '{key}'"))
}

/// Прочитать секрет. `Ok(None)` — если его нет.
pub fn load(key: &str) -> Result<Option<String>> {
    let mut ptr: *mut CREDENTIALW = std::ptr::null_mut();
    match unsafe { CredReadW(&target(key), CRED_TYPE_GENERIC, None, &mut ptr) } {
        Ok(()) => {}
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("не удалось прочитать секрет '{key}'")),
    }
    let value = unsafe {
        let cred = &*ptr;
        let bytes = std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize);
        let s = String::from_utf8_lossy(bytes).into_owned();
        CredFree(ptr as *const _);
        s
    };
    Ok(Some(value))
}

/// Удалить секрет. Отсутствие секрета ошибкой не считается.
pub fn delete(key: &str) -> Result<()> {
    match unsafe { CredDeleteW(&target(key), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(e) => Err(e).with_context(|| format!("не удалось удалить секрет '{key}'")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip() {
        let key = "selftest";
        super::store(key, "значение-✓").unwrap();
        assert_eq!(super::load(key).unwrap().as_deref(), Some("значение-✓"));
        super::delete(key).unwrap();
        assert_eq!(super::load(key).unwrap(), None);
        super::delete(key).unwrap();
    }
}
