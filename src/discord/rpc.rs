//! Минимальный клиент официального локального Discord RPC поверх IPC.
//!
//! Поддерживает: рукопожатие, команды с nonce и ожиданием ответа, подписки на события,
//! ответы на PING и корректное закрытие соединения.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::sync::{mpsc, oneshot};

use super::ipc::{self, Opcode};

/// Ошибка Discord RPC.
#[derive(Debug, Clone, thiserror::Error)]
pub enum RpcError {
    #[error("Discord не запущен")]
    NotRunning,
    /// Discord ответил событием ERROR на команду.
    #[error("Discord RPC ошибка {code}: {message}")]
    Api { code: i64, message: String },
    /// Discord закрыл соединение (opcode CLOSE).
    #[error("Discord закрыл соединение ({code}): {message}")]
    Closed { code: i64, message: String },
    #[error("тайм-аут ожидания ответа Discord на {0}")]
    Timeout(String),
    #[error("ошибка IPC: {0}")]
    Io(String),
    #[error("неожиданный ответ Discord: {0}")]
    Protocol(String),
}

impl RpcError {
    /// Человекочитаемое пояснение для известных кодов Discord RPC.
    pub fn hint(&self) -> Option<&'static str> {
        let code = match self {
            RpcError::Api { code, .. } | RpcError::Closed { code, .. } => *code,
            _ => return None,
        };
        Some(match code {
            4000 if matches!(self, RpcError::Closed { .. }) => {
                "неверный Client ID (проверьте Application ID в Discord Developer Portal)"
            }
            4006 => "нет прав: токен не содержит нужного scope (нужен rpc.voice.read)",
            4007 => "неверный Client ID",
            4009 => "недействительный токен доступа — требуется повторная авторизация",
            5000 => {
                "ошибка OAuth2: пользователь отклонил запрос, либо Discord не выдал scope \
                 rpc.voice.read этому приложению (вы должны быть владельцем приложения \
                 или тестером в Developer Portal)"
            }
            _ => return None,
        })
    }
}

/// Входящее асинхронное сообщение от Discord.
#[derive(Debug, Clone)]
pub enum Incoming {
    /// Событие подписки (`cmd: DISPATCH`).
    Event { evt: String, data: Value },
    /// Соединение закрыто; после этого сообщений больше не будет.
    Closed(RpcError),
}

type Pending = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, RpcError>>>>>;

pub struct RpcClient {
    writer: Arc<tokio::sync::Mutex<WriteHalf<NamedPipeClient>>>,
    pending: Pending,
    /// Данные события READY (версия, конфиг, пользователь).
    pub ready: Value,
    /// Номер пайпа, к которому подключились.
    pub pipe_index: u8,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for RpcClient {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl RpcClient {
    /// Подключиться к Discord и выполнить рукопожатие.
    pub async fn connect(client_id: &str) -> Result<(Self, mpsc::UnboundedReceiver<Incoming>), RpcError> {
        let (pipe, pipe_index) = ipc::open_pipe().await.map_err(|e| match e {
            ipc::ConnectError::NotRunning => RpcError::NotRunning,
            other => RpcError::Io(other.to_string()),
        })?;
        let (mut rd, mut wr) = tokio::io::split(pipe);

        ipc::write_frame(&mut wr, Opcode::Handshake, &json!({ "v": 1, "client_id": client_id }))
            .await
            .map_err(|e| RpcError::Io(e.to_string()))?;

        let first = tokio::time::timeout(Duration::from_secs(10), ipc::read_frame(&mut rd))
            .await
            .map_err(|_| RpcError::Timeout("HANDSHAKE".into()))?
            .map_err(|e| RpcError::Io(e.to_string()))?;
        let ready = match first {
            (Opcode::Frame, v) if v["evt"] == "READY" => v["data"].clone(),
            (Opcode::Close, v) => return Err(closed_from(&v)),
            (op, v) => return Err(RpcError::Protocol(format!("{op:?}: {v}"))),
        };

        let writer = Arc::new(tokio::sync::Mutex::new(wr));
        let pending: Pending = Arc::default();
        let (tx, rx) = mpsc::unbounded_channel();
        let reader = tokio::spawn(read_loop(rd, writer.clone(), pending.clone(), tx));

        Ok((
            Self {
                writer,
                pending,
                ready,
                pipe_index,
                reader,
            },
            rx,
        ))
    }

    /// Отправить команду и дождаться ответа с тем же nonce.
    pub async fn request(
        &self,
        cmd: &str,
        args: Value,
        evt: Option<&str>,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let nonce = uuid::Uuid::new_v4().to_string();
        let mut payload = json!({ "cmd": cmd, "args": args, "nonce": nonce });
        if let Some(evt) = evt {
            payload["evt"] = json!(evt);
        }
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(nonce.clone(), tx);

        let sent = {
            let mut w = self.writer.lock().await;
            ipc::write_frame(&mut *w, Opcode::Frame, &payload).await
        };
        if let Err(e) = sent {
            self.pending.lock().unwrap().remove(&nonce);
            return Err(RpcError::Io(e.to_string()));
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(RpcError::Io("соединение закрыто".into())),
            Err(_) => {
                self.pending.lock().unwrap().remove(&nonce);
                Err(RpcError::Timeout(cmd.into()))
            }
        }
    }

    pub async fn subscribe(&self, evt: &str, args: Value) -> Result<Value, RpcError> {
        self.request("SUBSCRIBE", args, Some(evt), Duration::from_secs(10))
            .await
    }
}

fn closed_from(v: &Value) -> RpcError {
    RpcError::Closed {
        code: v["code"].as_i64().unwrap_or(-1),
        message: v["message"].as_str().unwrap_or("").to_string(),
    }
}

async fn read_loop(
    mut rd: ReadHalf<NamedPipeClient>,
    writer: Arc<tokio::sync::Mutex<WriteHalf<NamedPipeClient>>>,
    pending: Pending,
    tx: mpsc::UnboundedSender<Incoming>,
) {
    let reason = loop {
        let (op, v) = match ipc::read_frame(&mut rd).await {
            Ok(f) => f,
            Err(e) => break RpcError::Io(e.to_string()),
        };
        match op {
            Opcode::Frame => {
                let nonce = v["nonce"].as_str().map(str::to_owned);
                let waiter = nonce.and_then(|n| pending.lock().unwrap().remove(&n));
                if let Some(waiter) = waiter {
                    let res = if v["evt"] == "ERROR" {
                        Err(RpcError::Api {
                            code: v["data"]["code"].as_i64().unwrap_or(-1),
                            message: v["data"]["message"].as_str().unwrap_or("").to_string(),
                        })
                    } else {
                        Ok(v["data"].clone())
                    };
                    let _ = waiter.send(res);
                } else if let Some(evt) = v["evt"].as_str() {
                    let _ = tx.send(Incoming::Event {
                        evt: evt.to_string(),
                        data: v["data"].clone(),
                    });
                }
            }
            Opcode::Ping => {
                let mut w = writer.lock().await;
                let _ = ipc::write_frame(&mut *w, Opcode::Pong, &v).await;
            }
            Opcode::Close => break closed_from(&v),
            Opcode::Pong | Opcode::Handshake => {}
        }
    };
    for (_, waiter) in pending.lock().unwrap().drain() {
        let _ = waiter.send(Err(reason.clone()));
    }
    let _ = tx.send(Incoming::Closed(reason));
}
