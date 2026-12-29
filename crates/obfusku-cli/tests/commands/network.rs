use crate::support::{bin, write_temp};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Output, Stdio};

fn run(source: &str) -> Output {
    let file = write_temp(source);
    bin().arg("run").arg(file.path()).output().unwrap()
}

#[test]
fn an_exchange_sends_the_request_and_reads_status_headers_and_body() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let peer = std::thread::spawn(move || {
        let (stream, _) = server.accept().unwrap();
        let mut from = BufReader::new(stream);
        let mut request = String::new();
        while !request.ends_with("\r\n\r\n") {
            assert!(from.read_line(&mut request).unwrap() > 0);
        }
        let mut body = [0; 2];
        from.read_exact(&mut body).unwrap();
        from.get_mut()
            .write_all(b"HTTP/1.1 201 Created\r\nX-A: b\r\nContent-Length: 4\r\n\r\ndone")
            .unwrap();
        request + std::str::from_utf8(&body).unwrap()
    });

    let out = run(&format!(
        "r ≔ ⟡ ⌁⇅(\"POST\", \"http://127.0.0.1:{port}/x\", ⍬, ⌭⌘(\"hi\")) {{\n  \
         (status, headers, body) → (u ≔ ⌁↑(⍕(status))  v ≔ ⌁↑(⍕(headers))  ⌁↑⎚(body))\n}}\n❧\n"
    ));

    let request = peer.join().unwrap();
    assert!(request.starts_with("POST /x HTTP/1.1\r\n"), "{request}");
    assert!(request.contains("Content-Length: 2\r\n"), "{request}");
    assert!(request.ends_with("hi"), "{request}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    for expected in ["201", "\"x-a\" ↦ \"b\"", "done"] {
        assert!(stdout.contains(expected), "{expected} not in {out:?}");
    }
}

#[test]
fn a_program_listens_answers_and_cannot_use_a_closed_port() {
    let source = "λserve(c: ⊶): ∅ → (\n  got ≔ ⌁↓⊶(c, 16)\n  sent ≔ ⌁↑⊶(c, got)\n  \
                  ⌁⊖⊶(c)\n)\ns ≔ ⌁⊕⊸(\"127.0.0.1\", PORT)\nready ≔ ⌁↑(\"ready\")\n\
                  one ≔ serve(⌁↓⊸(s))\nshut ≔ ⌁⊖⊸(s)\nlate ≔ ⌁↓⊸(s)\n❧\n";
    // The program cannot report a port it was given as 0, so pick a free one.
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let file = write_temp(&source.replace("PORT", &port.to_string()));
    let mut child = bin()
        .arg("run")
        .arg(file.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "ready");

    let mut peer = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    peer.write_all(b"echo").unwrap();
    let mut answer = String::new();
    peer.read_to_string(&mut answer).unwrap();
    assert_eq!(answer, "echo");

    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("⌁⊶"));
}

#[test]
fn a_refused_connection_is_a_catchable_network_error() {
    let out = run(
        "r ≔ ☊ (⌁↑⊶(⌁⊕⊶(\"127.0.0.1\", 1), ⌭⌘(\"\"))) λ(e) → ⟡ e {\n  \
         ☇(tag, m) → ⌁↑(tag)\n  ⟢ _ → ☄ e\n}\n❧\n",
    );
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("⌁⊶"));
}
