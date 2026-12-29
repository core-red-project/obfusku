use crate::support::{bin, write_temp};

/// A project whose entry starts the interpreter itself, the one program every
/// platform the tests run on is sure to have.
fn run_under(grant: &str) -> (Option<i32>, String) {
    let child = write_temp("r ≔ ⌁↑(\"from the child\")\n❧\n");
    let quote = |p: &std::path::Path| p.display().to_string().replace('\\', "\\\\");
    let interpreter = quote(env!("CARGO_BIN_EXE_obfusku").as_ref());
    let source = format!(
        "r ≔ ⟡ ⌁⇅⏵(\"{interpreter}\", [\"run\", \"{}\"], ⌭⊠(0, 0)) {{\n  \
         (code, out, _) → (u ≔ ⌁↑(⍕(code))  ⌁↑⎚(out))\n}}\n❧\n",
        quote(child.path()),
    );
    let project = write_temp(&source);
    let dir = project.path().with_extension("d");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.obk"), &source).unwrap();
    let grant = grant.replace("ME", env!("CARGO_BIN_EXE_obfusku"));
    let manifest =
        format!("format = 2\nentry = \"main\"\n[capabilities]\nconsole = true\n{grant}\n");
    std::fs::write(dir.join("obfusku.toml"), manifest).unwrap();
    let out = bin().arg("run").arg(&dir).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let text = [out.stdout, out.stderr].concat();
    (
        out.status.code(),
        String::from_utf8_lossy(&text).into_owned(),
    )
}

#[test]
fn a_listed_program_runs_and_its_code_and_output_come_back() {
    for grant in ["run = true", "run = ['ME']"] {
        let (code, text) = run_under(grant);
        assert_eq!(code, Some(0), "{text}");
        assert!(text.contains("from the child"), "{text}");
    }
}

#[test]
fn a_program_outside_the_grant_does_not_start() {
    for (grant, why) in [
        ("run = ['other']", "⌁⊘"),
        ("run = false", "needs the 'run' capability"),
        ("run = 'other'", "'run' must be"),
    ] {
        let (code, text) = run_under(grant);
        assert_ne!(code, Some(0), "{grant}: {text}");
        assert!(
            text.contains(why) && !text.contains("from the child"),
            "{text}"
        );
    }
}
