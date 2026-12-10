use std::{
    fs::OpenOptions,
    io::{self, BufRead, Read, Write},
};

fn read_frame(reader: &mut impl BufRead) -> io::Result<String> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let length = length.unwrap();
    assert!(length < 8 * 1024 * 1024);
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(String::from_utf8(body).unwrap())
}

fn write_frame(writer: &mut impl Write, body: &str) {
    write!(writer, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    writer.flush().unwrap();
}

fn field<'a>(body: &'a str, name: &str) -> &'a str {
    let needle = format!("\"{name}\":");
    let tail = &body[body.find(&needle).unwrap() + needle.len()..];
    let tail = tail.trim_start();
    if tail.starts_with('"') {
        let mut escaped = false;
        for (index, ch) in tail.char_indices().skip(1) {
            if ch == '"' && !escaped {
                return &tail[..=index];
            }
            escaped = ch == '\\' && !escaped;
        }
        panic!("unterminated string");
    }
    &tail[..tail.find([',', '}']).unwrap_or(tail.len())]
}

fn respond(writer: &mut impl Write, id: &str, result: &str) {
    write_frame(
        writer,
        &format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{result}}}"#),
    );
}

fn main() {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let initialize = read_frame(&mut input).unwrap();
    assert_eq!(field(&initialize, "method"), "\"initialize\"");
    let log_path = std::env::args()
        .nth(2)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let uri = field(&initialize, "rootUri").trim_matches('"');
            let raw = uri.strip_prefix("file://").unwrap().as_bytes();
            let mut bytes = Vec::new();
            let mut index = 0;
            while index < raw.len() {
                if raw[index] == b'%' {
                    bytes.push(
                        u8::from_str_radix(
                            std::str::from_utf8(&raw[index + 1..index + 3]).unwrap(),
                            16,
                        )
                        .unwrap(),
                    );
                    index += 3;
                } else {
                    bytes.push(raw[index]);
                    index += 1;
                }
            }
            let path = String::from_utf8(bytes).unwrap();
            let path = if cfg!(windows) {
                path.trim_start_matches('/')
            } else {
                &path
            };
            std::path::PathBuf::from(path).join("lsp.log")
        });
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .unwrap();
    writeln!(log, "spawn {}", std::process::id()).unwrap();
    let initialize_id = field(&initialize, "id").to_owned();
    write_frame(
        &mut output,
        &format!(
            r#"{{"jsonrpc":"2.0","id":{initialize_id},"method":"workspace/workspaceFolders"}}"#
        ),
    );
    write_frame(
        &mut output,
        r#"{"jsonrpc":"2.0","id":"register","method":"client/registerCapability","params":{"registrations":[]}}"#,
    );
    let folders = read_frame(&mut input).unwrap();
    assert_eq!(field(&folders, "id"), initialize_id);
    assert!(folders.contains("st-workspace"));
    let registration = read_frame(&mut input).unwrap();
    assert!(registration.contains("-32601"));
    let pull = std::env::args().any(|arg| arg == "--pull");
    if pull {
        write_frame(
            &mut output,
            r#"{"jsonrpc":"2.0","id":"refresh","method":"workspace/diagnostic/refresh"}"#,
        );
        let response = read_frame(&mut input).unwrap();
        assert!(response.contains("\"result\":null"));
    }
    respond(
        &mut output,
        &initialize_id,
        if pull {
            r#"{"capabilities":{"callHierarchyProvider":true,"documentSymbolProvider":true,"diagnosticProvider":{"interFileDependencies":true,"workspaceDiagnostics":false}}}"#
        } else {
            r#"{"capabilities":{"callHierarchyProvider":true,"documentSymbolProvider":true}}"#
        },
    );
    assert!(read_frame(&mut input).unwrap().contains("initialized"));
    let mut uri = String::new();
    let mut text = String::new();
    let mut count = 0;
    let mut hanging = None;
    while let Ok(message) = read_frame(&mut input) {
        let method = field(&message, "method");
        writeln!(log, "{method}").unwrap();
        log.flush().unwrap();
        match method {
            "\"shutdown\"" => {
                respond(&mut output, field(&message, "id"), "null");
                assert!(read_frame(&mut input).unwrap().contains("exit"));
                return;
            }
            "\"textDocument/didOpen\"" => {
                assert!(uri.is_empty());
                uri = field(&message, "uri").to_owned();
                text = field(&message, "text").to_owned();
                count = 0;
                let version = field(&message, "version");
                if !text.contains("NO_DIAGNOSTICS") {
                    let version = if text.contains("VERSIONLESS") {
                        String::new()
                    } else if text.contains("STALE_DIAGNOSTICS") {
                        "\"version\":0,".into()
                    } else {
                        format!("\"version\":{version},")
                    };
                    let items = if text.contains("EMPTY_DIAGNOSTICS") {
                        "[]"
                    } else {
                        r#"[{"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}},"severity":2,"code":42,"message":"fixture diagnostic","source":"fixture"}]"#
                    };
                    write_frame(
                        &mut output,
                        &format!(
                            r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{{"uri":{uri},{version}"diagnostics":{items}}}}}"#
                        ),
                    );
                }
            }
            "\"textDocument/didClose\"" => {
                assert_eq!(field(&message, "uri"), uri);
                uri.clear();
            }
            "\"textDocument/diagnostic\"" => {
                assert!(pull && !uri.is_empty());
                assert_eq!(field(&message, "uri"), uri);
                if text.contains("HANG_PULL_DIAGNOSTICS") {
                    hanging = Some(field(&message, "id").to_owned());
                    continue;
                }
                if text.contains("SLOW_PULL_DIAGNOSTICS") {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
                if text.contains("PULL_UNCHANGED") {
                    respond(
                        &mut output,
                        field(&message, "id"),
                        r#"{"kind":"unchanged","resultId":"unexpected-cache"}"#,
                    );
                } else if text.contains("EMPTY_DIAGNOSTICS") {
                    respond(
                        &mut output,
                        field(&message, "id"),
                        r#"{"kind":"full","items":[]}"#,
                    );
                } else {
                    respond(
                        &mut output,
                        field(&message, "id"),
                        r#"{"kind":"full","items":[{"range":{"start":{"line":0,"character":8},"end":{"line":0,"character":12}},"severity":2,"code":"W009","message":"owned pull diagnostic","source":"fixture"}]}"#,
                    );
                }
            }
            "\"textDocument/documentSymbol\"" => {
                assert!(!uri.is_empty());
                count += 1;
                if text.contains("UNRESPONSIVE_SYMBOLS") {
                    loop {
                        std::thread::park();
                    }
                }
                if text.contains("HANG_SYMBOLS") {
                    hanging = Some(field(&message, "id").to_owned());
                    continue;
                }
                if text.contains("EMPTY_SYMBOLS") || text.contains("TRANSIENT_EMPTY") && count == 1
                {
                    respond(&mut output, field(&message, "id"), "[]");
                } else {
                    respond(
                        &mut output,
                        field(&message, "id"),
                        r#"[{"name":"Main","kind":2,"range":{"start":{"line":0,"character":0},"end":{"line":5,"character":11}},"selectionRange":{"start":{"line":0,"character":8},"end":{"line":0,"character":12}}},{"name":"Child","kind":5,"range":{"start":{"line":7,"character":0},"end":{"line":8,"character":18}},"selectionRange":{"start":{"line":7,"character":15},"end":{"line":7,"character":20}}}]"#,
                    );
                }
            }
            "\"textDocument/prepareCallHierarchy\"" => {
                if text.contains("HANG_CALLS") {
                    hanging = Some(field(&message, "id").to_owned());
                    continue;
                }
                if field(&message, "line") != "0" {
                    respond(&mut output, field(&message, "id"), "[]");
                    continue;
                }
                respond(
                    &mut output,
                    field(&message, "id"),
                    &format!(
                        r#"[{{"name":"Main","kind":2,"uri":{uri},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":5,"character":11}}}},"selectionRange":{{"start":{{"line":0,"character":8}},"end":{{"line":0,"character":12}}}},"data":{{"token":["opaque",7]}}}}]"#
                    ),
                );
            }
            "\"callHierarchy/outgoingCalls\"" => {
                assert!(message.contains("\"token\":[\"opaque\",7]"));
                if text.contains("SEMANTIC_FAILURE") || text.contains("METHOD_NOT_FOUND") {
                    let code = if text.contains("METHOD_NOT_FOUND") {
                        -32601
                    } else {
                        -32603
                    };
                    write_frame(
                        &mut output,
                        &format!(
                            r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":{code},"message":"fixture semantic failure"}}}}"#,
                            field(&message, "id")
                        ),
                    );
                    continue;
                }
                let target_uri = if text.contains("BAD_FILE_URI") {
                    "\"file:///tmp/child%2Fforbidden.st\""
                } else if text.contains("NON_FILE_URI") {
                    "\"untitled:child\""
                } else {
                    &uri
                };
                respond(
                    &mut output,
                    field(&message, "id"),
                    &format!(
                        r#"[{{"to":{{"name":"Child (FUNCTION_BLOCK)","kind":5,"uri":{target_uri},"range":{{"start":{{"line":7,"character":0}},"end":{{"line":8,"character":18}}}},"selectionRange":{{"start":{{"line":7,"character":15}},"end":{{"line":7,"character":20}}}}}},"fromRanges":[{{"start":{{"line":4,"character":0}},"end":{{"line":4,"character":5}}}}]}}]"#
                    ),
                );
            }
            "\"$/cancelRequest\"" => {
                if let Some(id) = hanging.take() {
                    assert_eq!(field(&message, "id"), id);
                    respond(&mut output, &id, "[]");
                }
            }
            _ => panic!("unexpected method {method}"),
        }
    }
}
