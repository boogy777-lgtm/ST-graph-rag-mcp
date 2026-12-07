use std::io::{self, BufRead, Read, Write};

fn read_frame(reader: &mut impl BufRead) -> io::Result<String> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = Some(value.trim().parse::<usize>().unwrap());
        }
    }
    let length = length.unwrap();
    assert!(length <= 64 * 1024);
    let mut body = vec![0_u8; length];
    reader.read_exact(&mut body)?;
    Ok(String::from_utf8(body).unwrap())
}

fn write_frame(writer: &mut impl Write, body: &str) {
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
    writer.flush().unwrap();
}

fn main() {
    let mode = std::env::args().nth(1).unwrap();
    if mode == "hang" {
        loop {
            std::thread::park();
        }
    }
    if mode == "exit" {
        return;
    }
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    if mode == "malformed" {
        stdout
            .write_all(b"Content-Length: 999999999\r\n\r\n")
            .unwrap();
        stdout.flush().unwrap();
        let mut ignored = Vec::new();
        stdin.read_to_end(&mut ignored).unwrap();
        return;
    }
    let shutdown = read_frame(&mut stdin).unwrap();
    assert!(shutdown.contains("\"method\":\"shutdown\""));
    assert!(shutdown.contains("\"jsonrpc\":\"2.0\""));
    if mode == "reject" {
        write_frame(
            &mut stdout,
            r#"{"jsonrpc":"2.0","id":"stgraph/shutdown","error":{"code":-32603,"message":"shutdown rejected"}}"#,
        );
    } else {
        write_frame(
            &mut stdout,
            r#"{"jsonrpc":"2.0","id":0,"method":"workspace/workspaceFolders"}"#,
        );
        write_frame(
            &mut stdout,
            r#"{"jsonrpc":"2.0","id":"0","method":"unknown/method"}"#,
        );
        let folders = read_frame(&mut stdin).unwrap();
        assert!(folders.contains("\"id\":0"));
        assert!(folders.contains("file:///workspace"));
        let unsupported = read_frame(&mut stdin).unwrap();
        assert!(unsupported.contains("\"id\":\"0\""));
        assert!(unsupported.contains("-32601"));
        let mut stderr = io::stderr().lock();
        stderr.write_all(&vec![b'x'; 200_000]).unwrap();
        stderr.write_all(b"TAIL-END").unwrap();
        stderr.flush().unwrap();
        write_frame(
            &mut stdout,
            r#"{"jsonrpc":"2.0","id":"stgraph/shutdown","result":null}"#,
        );
    }
    let exit = read_frame(&mut stdin).unwrap();
    assert!(exit.contains("\"method\":\"exit\""));
    assert!(!exit.contains("\"id\""));
}
