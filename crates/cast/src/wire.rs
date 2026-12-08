//! 控制面传输：TCP 行分隔 JSON（每行一个 `MessageBase`）。

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use rustynote_foundation::MessageBase;

use crate::err::CastError;

/// 单行最大长度，防止对端无 `\n` 灌包撑爆内存。
pub const MAX_LINE: usize = 4 * 1024 * 1024;

/// 一条控制面连接。
pub struct Wire {
    s: TcpStream,
    buf: Vec<u8>,
    eof: bool,
}

impl Wire {
    /// 包一层 TCP 连接，开启 TCP_NODELAY 并设置 200ms 读超时。
    pub fn from_stream(s: TcpStream) -> Result<Self, CastError> {
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_millis(200)))?;
        Ok(Self {
            s,
            buf: Vec::with_capacity(4096),
            eof: false,
        })
    }

    pub fn stream(&self) -> &TcpStream {
        &self.s
    }

    /// 设置读超时；`None` 表示阻塞读。
    pub fn set_read_timeout(&self, t: Option<Duration>) -> Result<(), CastError> {
        self.s.set_read_timeout(t)?;
        Ok(())
    }

    /// 发送一条消息（JSON + `\n`）。
    pub fn send(&mut self, m: &MessageBase) -> Result<(), CastError> {
        let mut s = serde_json::to_string(m)?;
        s.push('\n');
        self.s.write_all(s.as_bytes())?;
        self.s.flush()?;
        Ok(())
    }

    /// 阻塞接收一条消息；对端关闭返回 `CastError::Closed`。
    pub fn recv(&mut self) -> Result<MessageBase, CastError> {
        loop {
            if let Some(line) = self.take_line() {
                return parse_line(&line);
            }
            if !self.fill()? {
                return Err(CastError::Closed);
            }
        }
    }

    /// 带超时接收；超时或 EOF 返回 `Ok(None)`。
    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<Option<MessageBase>, CastError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(line) = self.take_line() {
                return Ok(Some(parse_line(&line)?));
            }
            if self.eof {
                return Ok(None);
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            if !self.fill()? {
                return Ok(None);
            }
        }
    }

    /// 取出一整行（不含换行）。
    fn take_line(&mut self) -> Option<String> {
        split_line(&mut self.buf)
    }

    /// 读一次底层套接字；返回 false 表示 EOF 或本次无数据。
    fn fill(&mut self) -> Result<bool, CastError> {
        if self.eof {
            return Ok(false);
        }
        let mut tmp = [0u8; 8192];
        match self.s.read(&mut tmp) {
            Ok(0) => {
                self.eof = true;
                Ok(false)
            }
            Ok(n) => {
                self.buf.extend_from_slice(&tmp[..n]);
                if self.buf.len() > MAX_LINE {
                    log::warn!("wire: 单行超限 {} 字节，丢弃缓冲", self.buf.len());
                    self.buf.clear();
                    return Err(CastError::Protocol("控制面单行超长".into()));
                }
                Ok(true)
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                Ok(false)
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => Ok(true),
            Err(e) => Err(CastError::Io(e)),
        }
    }

    /// 是否已读到 EOF。
    pub fn is_eof(&self) -> bool {
        self.eof
    }
}

fn parse_line(line: &str) -> Result<MessageBase, CastError> {
    MessageBase::from_json(line).map_err(|e| {
        log::warn!("wire: JSON 解析失败 {}", e);
        CastError::Json(e)
    })
}

/// 从缓冲里摘出一条完整行；跳过空行。无完整行返回 None。
pub fn split_line(buf: &mut Vec<u8>) -> Option<String> {
    loop {
        let pos = buf.iter().position(|b| *b == b'\n')?;
        let line: Vec<u8> = buf.drain(..=pos).collect();
        let s = String::from_utf8_lossy(&line[..line.len() - 1]);
        let trimmed = s.trim_end_matches('\r');
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::msg;

    #[test]
    fn parse_line_ok() {
        let m = MessageBase::master(msg::HEARTBEAT, serde_json::json!({}));
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(parse_line(&s).unwrap(), m);
        assert!(parse_line("not json").is_err());
    }

    #[test]
    fn split_line_handles_crlf_and_empty() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"{\"a\":1}\r\n\r\n{\"b\":2}");
        assert_eq!(split_line(&mut buf).unwrap(), "{\"a\":1}");
        // 第二行未收完
        assert!(split_line(&mut buf).is_none());
        buf.push(b'\n');
        assert_eq!(split_line(&mut buf).unwrap(), "{\"b\":2}");
        assert!(split_line(&mut buf).is_none());
    }

    #[test]
    fn split_line_utf8_payload() {
        let mut buf = Vec::new();
        let m = MessageBase::master(
            msg::CONNECTION_INFO,
            serde_json::json!({"name": "教师端-01"}),
        );
        buf.extend_from_slice(m.to_json().unwrap().as_bytes());
        buf.push(b'\n');
        let line = split_line(&mut buf).unwrap();
        assert_eq!(MessageBase::from_json(&line).unwrap(), m);
    }
}
