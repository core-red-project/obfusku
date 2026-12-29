use crate::support::{bin, write_temp};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Output, Stdio};

fn run(source: &str) -> Output {
    let file = write_temp(source);
    bin().arg("run").arg(file.path()).output().unwrap()
}

#[test]
fn a_bounded_channel_carries_every_value_and_then_says_it_is_closed() {
    let out = run("c ≔ ≋⊕(2)\nλproduce(n: ⟁): ∅ → ⟡ n ≡ 0 {\n  ◉ → ≋⊖(c)\n  \
         ⟢ ◎ → (u ≔ ≋↑(c, n)  produce(n ☠︎ 1))\n}\n\
         λsum(total: ⟁): ⟁ → ⟡ ≋↓(c) {\n  ⦰ → total\n  ⟢ ⧫(x) → sum(total ✚ x)\n}\n\
         p ≔ ⋔⊕(λ(u) → produce(100))\nr ≔ ⌁↑(⍕(sum(0)))\n❧\n");
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("5050\n"));
}

#[test]
fn a_task_gives_its_value_or_what_it_raised_even_from_a_parallel_worker() {
    let out = run("v ≔ ⌁↑(⍕(⋔↓(⋔⊕(λ(u) → 6 ✱ 7))))\nbad ≔ ⋔⊕(λ(u) → 1 ÷ 0)\n\
         e ≔ ⌁↑(⍕(☊ (⋔↓(bad)) λ(x) → ⟡ x {\n  ☇÷ → 99\n  ⟢ _ → 0\n}))\n\
         w ≔ ⌁↑(⍕(⇶(λ(n) → ⋔↓(⋔⊕(λ(u) → ⍕(n))), [1, 2])))\n❧\n");
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.starts_with("42\n99\n[\"1\", \"2\"]\n"), "{stdout}");
}

#[test]
fn what_cannot_cross_or_go_in_is_refused() {
    for (source, why) in [
        ("c ≔˚ 0\nt ≔ ⋔⊕(λ(u) → c)\n❧\n", "mutable cell cannot cross"),
        ("c ≔ ≋⊕(1)\nx ≔ ≋⊖(c)\ny ≔ ≋↑(c, 1)\n❧\n", "closed channel"),
        ("c ≔ ≋⊕(0)\nx ≔ ≋↑(c, 1)\n❧\n", "at least one"),
        ("c ≔ ≋⊕(1)\nx ≔ ≋↑(c, 1)\ny ≔ ≋↑(c, \"a\")\n❧\n", "mismatch"),
    ] {
        let out = run(source);
        assert!(!out.status.success(), "{source}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(why),
            "{out:?}"
        );
    }
}

#[test]
fn a_server_answers_a_second_client_while_the_first_is_silent() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let file = write_temp(&format!(
        "λserve(c: ⊶): ∅ → (\n  got ≔ ⌁↓⊶(c, 16)\n  sent ≔ ⌁↑⊶(c, got)\n  ⌁⊖⊶(c)\n)\n\
         λaccept(s: ⊸): ∅ → (\n  c ≔ ⌁↓⊸(s)\n  t ≔ ⋔⊕(λ(u) → serve(c))\n  accept(s)\n)\n\
         s ≔ ⌁⊕⊸(\"127.0.0.1\", {port})\nready ≔ ⌁↑(\"ready\")\nend ≔ accept(s)\n❧\n"
    ));
    let mut child = bin()
        .arg("run")
        .arg(file.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();

    let ask = |peer: &mut TcpStream, what: &[u8]| {
        peer.set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        peer.write_all(what).unwrap();
        let mut answer = Vec::new();
        peer.read_to_end(&mut answer).map(|_| answer)
    };
    let connect = || TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (mut first, mut second) = (connect(), connect());
    let answers = (ask(&mut second, b"two"), ask(&mut first, b"one"));
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(answers.0.unwrap(), b"two");
    assert_eq!(answers.1.unwrap(), b"one");
}
