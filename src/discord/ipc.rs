//! Низкоуровневый транспорт локального Discord RPC через named pipe
//! `\\.\pipe\discord-ipc-{0..9}`.
//!
//! Формат кадра: `u32 LE opcode` + `u32 LE длина` + JSON (UTF-8).

use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

/// Максимальный размер входящего кадра (защита от мусора в пайпе).
const MAX_FRAME: u32 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opcode {
    Handshake = 0,
    Frame = 1,
    Close = 2,
    Ping = 3,
    Pong = 4,
}

impl Opcode {
    fn from_u32(v: u32) -> Option<Self> {
        Some(match v {
            0 => Self::Handshake,
            1 => Self::Frame,
            2 => Self::Close,
            3 => Self::Ping,
            4 => Self::Pong,
            _ => return None,
        })
    }
}

/// Ошибка подключения к пайпу Discord.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// Ни один из пайпов `discord-ipc-0..9` не найден: Discord не запущен.
    #[error("Discord не запущен (IPC-канал не найден)")]
    NotRunning,
    #[error("ошибка открытия IPC-канала Discord: {0}")]
    Io(#[from] std::io::Error),
}

/// Открыть первый доступный пайп Discord.
pub async fn open_pipe() -> Result<(NamedPipeClient, u8), ConnectError> {
    // ERROR_PIPE_BUSY = 231: пайп существует, но все экземпляры заняты.
    const ERROR_PIPE_BUSY: i32 = 231;
    let mut last_busy = None;
    for i in 0..10u8 {
        let name = format!(r"\\.\pipe\discord-ipc-{i}");
        // Немного повторов на случай «занятого» пайпа.
        for _ in 0..5 {
            match ClientOptions::new().open(&name) {
                Ok(client) => return Ok((client, i)),
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                    last_busy = Some(e);
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => return Err(e.into()),
            }
        }
    }
    match last_busy {
        Some(e) => Err(e.into()),
        None => Err(ConnectError::NotRunning),
    }
}

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, op: Opcode, payload: &Value) -> Result<()> {
    let body = serde_json::to_vec(payload)?;
    let mut buf = Vec::with_capacity(8 + body.len());
    buf.extend_from_slice(&(op as u32).to_le_bytes());
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(&body);
    w.write_all(&buf).await?;
    w.flush().await?;
    Ok(())
}

pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> Result<(Opcode, Value)> {
    let mut header = [0u8; 8];
    r.read_exact(&mut header).await?;
    let op = u32::from_le_bytes(header[0..4].try_into().unwrap());
    let len = u32::from_le_bytes(header[4..8].try_into().unwrap());
    if len > MAX_FRAME {
        bail!("слишком большой кадр Discord IPC: {len} байт");
    }
    let mut body = vec![0u8; len as usize];
    r.read_exact(&mut body).await?;
    let Some(op) = Opcode::from_u32(op) else {
        bail!("неизвестный opcode Discord IPC: {op}");
    };
    let value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body)?
    };
    Ok((op, value))
}
