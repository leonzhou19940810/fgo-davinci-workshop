//! A short-lived scrcpy 2.7 control-only connection. No desktop clipboard or CV.
//! It exists only while the user is asked to copy their Reqable API key.
use super::run_adb;
use crate::{device_operation::OperationCancellation, platform};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    time::{Duration, Instant},
};

const MAX_TEXT: usize = 64 * 1024;

pub(super) struct ClipboardReader<S = TcpStream> {
    socket: S,
    buffer: Vec<u8>,
    discard_reply: bool,
    // Drop the control socket before removing the device-side service.
    _server: Option<ClipboardServer>,
}

struct ClipboardServer {
    adb_path: PathBuf,
    serial: String,
    jar: String,
    forward: Option<String>,
    child: Option<Child>,
}

impl ClipboardReader {
    pub(super) fn start(
        adb_path: &Path,
        jar_path: &Path,
        serial: &str,
        cancellation: &OperationCancellation,
    ) -> Result<Self, String> {
        cancellation.check()?;
        if !jar_path.is_file() {
            return Err("找不到 scrcpy-server.jar，无法读取模拟器剪贴板".into());
        }
        let id = uuid::Uuid::new_v4();
        let scid = u32::from_be_bytes(id.as_bytes()[..4].try_into().unwrap()) & 0x7fff_ffff;
        let mut server = ClipboardServer {
            adb_path: adb_path.into(),
            serial: serial.into(),
            jar: format!("/data/local/tmp/mash-clipboard-{}.jar", id.simple()),
            forward: None,
            child: None,
        };
        let jar_path = jar_path.to_str().ok_or("scrcpy 资源路径无效")?;
        run_adb(adb_path, &["-s", serial, "push", jar_path, &server.jar])
            .map_err(|_| "无法准备模拟器剪贴板读取服务")?;
        cancellation.check()?;
        let output = run_adb(
            adb_path,
            &[
                "-s",
                serial,
                "forward",
                "tcp:0",
                &format!("localabstract:scrcpy_{scid:08x}"),
            ],
        )
        .map_err(|_| "无法连接模拟器剪贴板服务")?;
        let port = parse_port(&output)?;
        server.forward = Some(format!("tcp:{port}"));
        let mut command = crate::adb::adb_command(adb_path);
        command
            .args(["-s", serial, "shell", &server_command(&server.jar, scid)])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        server.child = Some(command.spawn().map_err(|_| "无法启动模拟器剪贴板服务")?);
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            cancellation.check()?;
            if server
                .child
                .as_mut()
                .unwrap()
                .try_wait()
                .map_err(|_| "无法检查剪贴板服务")?
                .is_some()
            {
                return Err("模拟器剪贴板服务已退出，请检查 Android 版本和 ADB 权限".into());
            }
            if let Ok(mut socket) = TcpStream::connect_timeout(&address, Duration::from_millis(250))
            {
                socket
                    .set_read_timeout(Some(Duration::from_millis(250)))
                    .map_err(|_| "无法配置剪贴板连接")?;
                // ADB forwarding can accept before scrcpy's abstract socket is ready.
                // The server emits this dummy byte only after accepting control.
                let mut dummy = [255];
                if socket.read_exact(&mut dummy).is_ok() && dummy == [0] {
                    socket
                        .set_write_timeout(Some(Duration::from_millis(250)))
                        .map_err(|_| "无法配置剪贴板连接")?;
                    return Ok(Self {
                        socket,
                        buffer: Vec::new(),
                        discard_reply: false,
                        _server: Some(server),
                    });
                }
            }
            cancellation.wait(Duration::from_millis(100));
        }
        Err("连接模拟器剪贴板超时，请重试".into())
    }
}

impl<S: Read + Write> ClipboardReader<S> {
    #[cfg(test)]
    pub(super) fn with_test_socket(socket: S) -> Self {
        Self {
            socket,
            buffer: Vec::new(),
            discard_reply: false,
            _server: None,
        }
    }

    pub(super) fn pull_current_text(
        &mut self,
        mut focused: impl FnMut() -> Result<bool, String>,
        cancellation: &OperationCancellation,
        reconnect: impl FnOnce() -> Result<Self, String>,
    ) -> Result<Option<String>, String> {
        let mut verify_focus = |pending: bool| {
            let confirmed = focused().map_err(|_| {
                "无法核实 Reqable 前台窗口，请保持应用打开或手动粘贴 API key".to_owned()
            })?;
            if !confirmed && pending {
                return Err("无法确认 Reqable 仍在前台，已停止读取剪贴板".to_owned());
            }
            Ok(confirmed)
        };
        if !verify_focus(!self.discard_reply && !self.buffer.is_empty())? {
            return Ok(None);
        }
        cancellation.check()?;
        // GET_CLIPBOARD replies have no request ID. After a timeout, discard
        // the late packet before sending anything else. If it never arrived
        // (e.g. an empty clipboard), only a new socket can isolate that request.
        if self.discard_reply {
            if self.next_text()?.is_none() || !self.buffer.is_empty() {
                cancellation.check()?;
                *self = reconnect()?;
            }
            self.discard_reply = false;
            if !verify_focus(false)? {
                return Ok(None);
            }
            cancellation.check()?;
        }
        if self.buffer.is_empty() {
            self.request_current()?;
            verify_focus(true)?;
            cancellation.check()?;
        }
        let buffered = self.buffer.len();
        let text = self.next_text()?;
        self.discard_reply = if text.is_some() {
            !self.buffer.is_empty()
        } else {
            self.buffer.len() == buffered
        };
        let confirmed = verify_focus(!self.discard_reply && !self.buffer.is_empty())?;
        cancellation.check()?;
        Ok(text.filter(|_| confirmed))
    }

    fn request_current(&mut self) -> Result<(), String> {
        // scrcpy 2.7 TYPE_GET_CLIPBOARD, COPY_KEY_NONE. Never inject a copy key.
        self.socket
            .write_all(&[8, 0])
            .and_then(|_| self.socket.flush())
            .map_err(|_| "无法请求模拟器剪贴板内容".into())
    }

    fn next_text(&mut self) -> Result<Option<String>, String> {
        if let Some(text) = decode_clipboard(&mut self.buffer)? {
            return Ok(Some(text));
        }
        let mut bytes = [0; 4096];
        match self.socket.read(&mut bytes) {
            Ok(0) => Err("模拟器剪贴板连接已断开，请重试".into()),
            Ok(length) => {
                self.buffer.extend_from_slice(&bytes[..length]);
                decode_clipboard(&mut self.buffer)
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                Ok(None)
            }
            Err(_) => Err("无法读取模拟器剪贴板，请重试".into()),
        }
    }
}

fn parse_port(output: &[u8]) -> Result<u16, String> {
    std::str::from_utf8(output)
        .ok()
        .and_then(|value| value.trim().parse::<u16>().ok())
        .filter(|port| *port != 0)
        .ok_or_else(|| "模拟器剪贴板转发端口无效".into())
}

fn server_command(jar: &str, scid: u32) -> String {
    // scrcpy 2.7 answers GET_CLIPBOARD(COPY_KEY_NONE) only with autosync disabled.
    // There is no host-clipboard synchronization and this process is closed once
    // one valid key is received, cancelled, or timed out. No COPY/CUT/PASTE is sent.
    format!("CLASSPATH={jar} app_process / com.genymobile.scrcpy.Server 2.7 scid={scid:08x} video=false audio=false control=true tunnel_forward=true send_device_meta=false clipboard_autosync=false power_on=false cleanup=false log_level=error")
}

fn decode_clipboard(buffer: &mut Vec<u8>) -> Result<Option<String>, String> {
    if buffer.first().is_some_and(|kind| *kind != 0) {
        return Err("模拟器剪贴板协议无效".into());
    }
    if buffer.len() < 5 {
        return Ok(None);
    }
    let length = u32::from_be_bytes(buffer[1..5].try_into().unwrap()) as usize;
    if length > MAX_TEXT {
        return Err("模拟器剪贴板文本过长，请只复制 API key".into());
    }
    if buffer.len() < length + 5 {
        return Ok(None);
    }
    let text = std::str::from_utf8(&buffer[5..5 + length])
        .map_err(|_| "模拟器剪贴板文本编码无效")?
        .to_owned();
    buffer.drain(..5 + length);
    Ok(Some(text))
}

impl Drop for ClipboardServer {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(forward) = &self.forward {
            let _ = run_adb(
                &self.adb_path,
                &["-s", &self.serial, "forward", "--remove", forward],
            );
        }
        let _ = platform::output_with_timeout(
            crate::adb::adb_command(&self.adb_path).args([
                "-s",
                &self.serial,
                "shell",
                &format!("rm -f {}", self.jar),
            ]),
            Duration::from_secs(2),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unexpected_reconnect<S>() -> Result<ClipboardReader<S>, String> {
        panic!("the current connection is sufficient")
    }

    fn packet(text: &str) -> Vec<u8> {
        let mut bytes = vec![0];
        bytes.write_all(&(text.len() as u32).to_be_bytes()).unwrap();
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }

    #[test]
    fn read_only_request_and_clipboard_response_use_scrcpy_27_framing() {
        let mut reader = ClipboardReader::with_test_socket(std::io::Cursor::new(Vec::new()));
        reader.request_current().unwrap();
        assert_eq!(reader.socket.get_ref(), &[0x08, 0x00]);
        reader.socket.get_mut().extend(packet("测试-token"));
        assert_eq!(reader.next_text().unwrap().as_deref(), Some("测试-token"));
    }

    #[test]
    fn repeated_pulls_read_unchanged_text_and_discard_a_reply_after_focus_loss() {
        let mut reader = ClipboardReader::with_test_socket(std::io::Cursor::new(Vec::new()));
        let cancel = OperationCancellation::default();
        assert_eq!(
            reader
                .pull_current_text(|| Ok(false), &cancel, unexpected_reconnect)
                .unwrap(),
            None
        );
        let error = reader
            .pull_current_text(|| Err("private".into()), &cancel, unexpected_reconnect)
            .unwrap_err();
        assert!(error.contains("前台窗口") && !error.contains("private"));
        assert_eq!(reader.socket.position(), 0);
        for accept in [true, true, false] {
            let start = reader.socket.position() as usize;
            reader.socket.get_mut().extend([0xff, 0xff]);
            reader.socket.get_mut().extend(packet("same-token"));
            let mut checks = [true, true, accept].into_iter();
            let result = reader
                .pull_current_text(|| Ok(checks.next().unwrap()), &cancel, unexpected_reconnect)
                .unwrap();
            assert_eq!(result.as_deref(), accept.then_some("same-token"));
            assert_eq!(&reader.socket.get_ref()[start..start + 2], &[8, 0]);
            assert!(checks.next().is_none());
        }
    }

    #[test]
    fn lost_focus_before_read_does_not_consume_the_clipboard() {
        let mut reader = ClipboardReader::with_test_socket(std::io::Cursor::new(vec![0xff; 10]));
        let mut checks = [true, false].into_iter();
        assert!(reader
            .pull_current_text(
                || Ok(checks.next().unwrap()),
                &OperationCancellation::default(),
                unexpected_reconnect,
            )
            .is_err());
        assert_eq!(reader.socket.position(), 2);
    }

    #[derive(Default)]
    struct DelayedReply {
        requests: usize,
        reads: usize,
        incoming: std::collections::VecDeque<u8>,
    }

    impl Write for DelayedReply {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            assert_eq!(bytes, [8, 0]);
            self.requests += 1;
            if self.requests == 2 {
                assert!(
                    self.incoming.is_empty(),
                    "old reply must be drained before requesting"
                );
                self.incoming.extend(packet("fresh"));
            }
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Read for DelayedReply {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            self.reads += 1;
            if self.incoming.is_empty() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            self.incoming.read(bytes)
        }
    }

    #[test]
    fn delayed_reply_during_focus_loss_is_discarded_before_the_next_request() {
        let cancel = OperationCancellation::default();
        let mut reader = ClipboardReader::with_test_socket(DelayedReply::default());
        assert_eq!(
            reader
                .pull_current_text(|| Ok(true), &cancel, unexpected_reconnect)
                .unwrap(),
            None
        );
        reader.socket.incoming.extend(packet("stale"));
        assert_eq!(
            reader
                .pull_current_text(|| Ok(false), &cancel, unexpected_reconnect)
                .unwrap(),
            None
        );
        assert_eq!((reader.socket.requests, reader.socket.reads), (1, 1));
        let text = reader
            .pull_current_text(|| Ok(true), &cancel, unexpected_reconnect)
            .unwrap();
        assert_eq!(text.as_deref(), Some("fresh"));
        assert_eq!((reader.socket.requests, reader.socket.reads), (2, 3));
    }

    #[test]
    fn missing_reply_cannot_contaminate_a_later_request_or_block_copying() {
        let cancel = OperationCancellation::default();
        let mut reader = ClipboardReader::with_test_socket(DelayedReply::default());
        assert_eq!(
            reader
                .pull_current_text(|| Ok(true), &cancel, unexpected_reconnect)
                .unwrap(),
            None
        );
        let text = reader
            .pull_current_text(
                || Ok(true),
                &cancel,
                || {
                    Ok(ClipboardReader::with_test_socket(DelayedReply {
                        requests: 1,
                        ..Default::default()
                    }))
                },
            )
            .unwrap();
        assert_eq!(text.as_deref(), Some("fresh"));
    }

    #[test]
    fn fragmented_reply_never_crosses_a_focus_change_or_requests_twice() {
        let cancel = OperationCancellation::default();
        let reply = packet("split-token");
        for still_focused in [true, false] {
            let mut bytes = vec![0xff, 0xff];
            bytes.extend(&reply[..6]);
            let mut reader = ClipboardReader::with_test_socket(std::io::Cursor::new(bytes));
            assert_eq!(
                reader
                    .pull_current_text(|| Ok(true), &cancel, unexpected_reconnect)
                    .unwrap(),
                None
            );
            let offset = reader.socket.position();
            reader.socket.get_mut().extend(&reply[6..]);
            let result =
                reader.pull_current_text(|| Ok(still_focused), &cancel, unexpected_reconnect);
            if still_focused {
                assert_eq!(result.unwrap().as_deref(), Some("split-token"));
            } else {
                assert!(result.is_err());
                assert_eq!(reader.socket.position(), offset);
            }
            assert_eq!(&reader.socket.get_ref()[2..], &reply);
        }
    }

    #[test]
    fn fragmented_utf8_and_consecutive_copies_preserve_message_boundaries() {
        let first = packet("测试 key");
        let mut buffer = Vec::new();
        for byte in &first[..first.len() - 1] {
            buffer.push(*byte);
            assert_eq!(decode_clipboard(&mut buffer).unwrap(), None);
        }
        buffer.push(*first.last().unwrap());
        buffer.extend(packet("next"));
        assert_eq!(
            decode_clipboard(&mut buffer).unwrap().as_deref(),
            Some("测试 key")
        );
        assert_eq!(
            decode_clipboard(&mut buffer).unwrap().as_deref(),
            Some("next")
        );
        assert!(buffer.is_empty());
    }

    #[test]
    fn empty_invalid_oversized_and_non_utf8_payloads_are_handled_without_echoing_data() {
        assert_eq!(decode_clipboard(&mut packet("")).unwrap(), Some("".into()));
        for mut bytes in [vec![1], vec![0, 0, 1, 0, 1], vec![0, 0, 0, 0, 1, 255]] {
            assert!(decode_clipboard(&mut bytes).is_err());
        }
        assert!(parse_port(b"0").is_err());
        assert_eq!(parse_port(b"12345\r\n").unwrap(), 12345);
    }

    #[test]
    fn server_only_enables_a_temporary_control_channel() {
        let command = server_command("/data/local/tmp/test.jar", 42);
        assert!(!command.contains("clipboard_autosync=true"));
        for option in [
            "clipboard_autosync=false",
            "video=false",
            "audio=false",
            "control=true",
            "send_device_meta=false",
            "power_on=false",
            "scid=0000002a",
        ] {
            assert!(command.contains(option));
        }
    }
}
