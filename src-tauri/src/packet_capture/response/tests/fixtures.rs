// Fixtures: kept in the parent test module to preserve test names and access.

const URL: &str = "https://le1-ios-fate.bilibiligame.net/rongame_beta//rgfate/60_1001/ac.php?_userId=private&_key=toplogin&token=secret";
const JP_URL: &str = "https://game.fate-go.jp/login/top?userId=private&authKey=secret#fragment";

fn complete_response() -> LoginResponse {
    LoginResponse {
        capture_id: uuid::Uuid::new_v4().to_string(),
        captured_at: 1,
        items: vec![],
        record_id: 42,
        url: target_url(Server::Cn, URL).unwrap(),
        status_code: 200,
        byte_length: 12,
        format: "JSON".into(),
        body: "{\"cache\":{}}".into(),
    }
}

// A local HTTP fixture checks the actual Reqable JSON exchange, never game data.
fn server(
    replies: Vec<serde_json::Value>,
) -> (u16, thread::JoinHandle<Vec<(String, serde_json::Value)>>) {
    server_with_status(replies.into_iter().map(|reply| ("200 OK", reply)).collect())
}

fn server_with_status(
    replies: Vec<(&'static str, serde_json::Value)>,
) -> (u16, thread::JoinHandle<Vec<(String, serde_json::Value)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, reply) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            requests.push(read_request(&mut stream));
            let body = reply.to_string();
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        }
        requests
    });
    (port, handle)
}

fn read_request(stream: &mut TcpStream) -> (String, serde_json::Value) {
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut buffer = Vec::new();
    let header_end = loop {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        buffer.push(byte[0]);
        if buffer.ends_with(b"\r\n\r\n") {
            break buffer.len();
        }
    };
    let headers = String::from_utf8(buffer.clone()).unwrap();
    let len = headers
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|len| len.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    buffer.resize(header_end + len, 0);
    stream.read_exact(&mut buffer[header_end..]).unwrap();
    let body = if len == 0 {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&buffer[header_end..]).unwrap()
    };
    (headers.lines().next().unwrap().into(), body)
}

fn captured(id: u64, uid: &str, body: Option<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"id":id,"uid":uid,"url":URL,"response":{"code":200,"body":body}})
}

fn jp_captured(id: u64, uid: &str, body: Option<serde_json::Value>) -> serde_json::Value {
    let mut record = captured(id, uid, body);
    record["url"] = JP_URL.into();
    record
}

// The filter succeeds, then every record request loses its connection. Keep
// accepting requests so a regression cannot hide behind a closed listener.
fn record_transport_failure_server(
    truncated_body: bool,
) -> (
    u16,
    std::sync::mpsc::Sender<()>,
    thread::JoinHandle<Vec<(String, serde_json::Value)>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (shutdown, finished) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        let began = Instant::now();
        let mut requests = Vec::new();
        while matches!(
            finished.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ) {
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "fixture timed out"
            );
            let (mut stream, _) = match listener.accept() {
                Ok(connection) => connection,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                Err(error) => panic!("{error}"),
            };
            // Windows inherits the listener's nonblocking mode on accepted streams.
            stream.set_nonblocking(false).unwrap();
            let request = read_request(&mut stream);
            if request.0.contains("/filter ") {
                let body = serde_json::json!((0..130).collect::<Vec<_>>()).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            } else if truncated_body {
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{",
                    )
                    .unwrap();
            }
            requests.push(request);
            // Drop the stream before sending a complete record response.
        }
        requests
    });
    (port, shutdown, worker)
}
