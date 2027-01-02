use std::fs;
use std::path::{Path, PathBuf};

const USAGE: &str = "\
Usage:
  axiomc init <dir> [--template=cli|rust-lib|wasm-pkg] [--force]
";

const RULES_LIB_AX: &str = r#"pub fn withdraw(balance: U64, amount: U64) -> U64
    requires (amount <= balance)
    ensures (result == balance - amount)
    ensures (result <= balance)
{
    return balance - amount;
}

pub fn clamp_u64(value: U64, lo: U64, hi: U64) -> U64
    requires (lo <= hi)
    ensures (result >= lo)
    ensures (result <= hi)
    ensures (not (value < lo) or result == lo)
    ensures (not (value > hi) or result == hi)
    ensures (not (value >= lo and value <= hi) or result == value)
{
    if (value < lo) { return lo; }
    if (value > hi) { return hi; }
    return value;
}

@test
fn rules_examples() -> Unit {
    assert(withdraw(100, 30) == 70);
    assert(withdraw(50, 50) == 0);
    assert(clamp_u64(5, 10, 20) == 10);
    assert(clamp_u64(15, 10, 20) == 15);
    assert(clamp_u64(25, 10, 20) == 20);
    return ();
}
"#;

const RULES_CLI_AX: &str = r#"pub fn withdraw(balance: U64, amount: U64) -> U64
    requires (amount <= balance)
    ensures (result == balance - amount)
    ensures (result <= balance)
{
    return balance - amount;
}

pub fn clamp_u64(value: U64, lo: U64, hi: U64) -> U64
    requires (lo <= hi)
    ensures (result >= lo)
    ensures (result <= hi)
    ensures (not (value < lo) or result == lo)
    ensures (not (value > hi) or result == hi)
    ensures (not (value >= lo and value <= hi) or result == value)
{
    if (value < lo) { return lo; }
    if (value > hi) { return hi; }
    return value;
}

fn main() -> Unit {
    let remaining = withdraw(100, 30);
    let bounded = clamp_u64(remaining, 0, 50);
    assert(bounded == 50);
    return ();
}

@test
fn rules_examples() -> Unit {
    assert(withdraw(100, 30) == 70);
    assert(withdraw(50, 50) == 0);
    assert(clamp_u64(5, 10, 20) == 10);
    assert(clamp_u64(15, 10, 20) == 15);
    assert(clamp_u64(25, 10, 20) == 20);
    return ();
}
"#;

const AGENTS_MD: &str = r#"# Agent Instructions (Axiom)

Whenever you modify `rules.ax` or any other `.ax` file in this project:

1. **Prove under the strict release profile:**
   ```bash
   axiomc check rules.ax --profile=verified-release --format=json
   ```
   Never weaken `ensures(...)` or tighten `requires(...)` just to make a proof pass.

2. **Check specification compatibility against the previous version:**
   ```bash
   axiomc diff <base.ax> rules.ax --format=json
   ```
   If `spec_approval_required: true`, surface the JSON output for human review.

3. **Audit contract strength with mutation testing:**
   ```bash
   axiomc audit --mutations rules.ax --profile=verified-release --format=json
   ```

4. **Run tests:**
   ```bash
   axiomc test rules.ax --profile=verified-release
   ```
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Template {
    Cli,
    RustLib,
    WasmPkg,
}

impl Template {
    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "cli" => Some(Self::Cli),
            "rust-lib" => Some(Self::RustLib),
            "wasm-pkg" => Some(Self::WasmPkg),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::RustLib => "rust-lib",
            Self::WasmPkg => "wasm-pkg",
        }
    }

    fn build_target(self) -> &'static str {
        match self {
            Self::Cli => "native",
            Self::RustLib => "rust-lib",
            Self::WasmPkg => "wasm-pkg",
        }
    }
}

pub fn command(args: &[String]) -> i32 {
    let mut dir: Option<PathBuf> = None;
    let mut template = Template::Cli;
    let mut force = false;
    let mut i = 0;

    while i < args.len() {
        let arg = &args[i];
        if arg == "--help" || arg == "-h" {
            print!("{USAGE}");
            return 0;
        } else if arg == "--force" {
            force = true;
        } else if let Some(val) = arg.strip_prefix("--template=") {
            match Template::parse(val) {
                Some(t) => template = t,
                None => {
                    eprintln!(
                        "axiomc init: unknown template `{val}` (expected cli, rust-lib, or wasm-pkg)"
                    );
                    return 2;
                }
            }
        } else if arg == "--template" {
            i += 1;
            let Some(val) = args.get(i) else {
                eprintln!("axiomc init: missing value for --template");
                return 2;
            };
            match Template::parse(val) {
                Some(t) => template = t,
                None => {
                    eprintln!(
                        "axiomc init: unknown template `{val}` (expected cli, rust-lib, or wasm-pkg)"
                    );
                    return 2;
                }
            }
        } else if arg.starts_with('-') {
            eprintln!("axiomc init: unknown flag `{arg}`");
            eprint!("{USAGE}");
            return 2;
        } else if dir.is_none() {
            dir = Some(PathBuf::from(arg));
        } else {
            eprintln!("axiomc init: unexpected argument `{arg}`");
            eprint!("{USAGE}");
            return 2;
        }
        i += 1;
    }

    let Some(dir) = dir else {
        eprintln!("axiomc init: missing target directory");
        eprint!("{USAGE}");
        return 2;
    };

    match scaffold(&dir, template, force) {
        Ok(()) => {
            println!(
                "Initialized Axiom {} project in {}",
                template.as_str(),
                dir.display()
            );
            println!("Next steps:");
            println!("  cd {}", dir.display());
            println!("  axiomc check rules.ax --profile=verified-release");
            println!("  axiomc test rules.ax --profile=verified-release");
            println!(
                "  axiomc build rules.ax --profile=verified-release --target={} --out-dir dist",
                template.build_target()
            );
            0
        }
        Err(msg) => {
            eprintln!("axiomc init: {msg}");
            1
        }
    }
}

fn scaffold(dir: &Path, template: Template, force: bool) -> Result<(), String> {
    for name in ["rules.ax", "README.md", "AGENTS.md"] {
        let path = dir.join(name);
        match path.symlink_metadata() {
            Ok(meta) if !meta.is_file() => {
                return Err(format!("{} is not a regular file", path.display()))
            }
            Ok(_) if !force => {
                return Err(format!(
                    "{} already exists (pass --force to overwrite)",
                    path.display()
                ))
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }

    fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create directory {}: {e}", dir.display()))?;

    let rules_src = match template {
        Template::Cli => RULES_CLI_AX,
        Template::RustLib | Template::WasmPkg => RULES_LIB_AX,
    };

    let readme = format!(
        "# Axiom Project ({tmpl})\n\n\
         ## Verify & Test\n\n\
         ```sh\n\
         axiomc check rules.ax --profile=verified-release\n\
         axiomc test rules.ax --profile=verified-release\n\
         axiomc audit --mutations rules.ax --profile=verified-release\n\
         ```\n\n\
         ## Build ({target})\n\n\
         ```sh\n\
         axiomc build rules.ax --profile=verified-release --target={target} --out-dir dist\n\
         ```\n",
        tmpl = template.as_str(),
        target = template.build_target(),
    );

    for (name, content) in [
        ("rules.ax", rules_src),
        ("README.md", &readme),
        ("AGENTS.md", AGENTS_MD),
    ] {
        use std::io::Write;
        let path = dir.join(name);
        fs::OpenOptions::new()
            .write(true)
            .create_new(!force)
            .create(force)
            .truncate(force)
            .open(&path)
            .and_then(|mut file| file.write_all(content.as_bytes()))
            .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("axiomc_init_test_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn scaffolds_all_templates_and_guards_overwrite() {
        for (name, tmpl) in [
            ("cli", Template::Cli),
            ("rust_lib", Template::RustLib),
            ("wasm_pkg", Template::WasmPkg),
        ] {
            let dir = temp_dir(name);
            scaffold(&dir, tmpl, false).expect("initial scaffold should succeed");
            assert!(dir.join("rules.ax").exists());
            assert!(dir.join("README.md").exists());
            assert!(dir.join("AGENTS.md").exists());

            // Second run without --force must fail
            assert!(scaffold(&dir, tmpl, false).is_err());
            // With --force it must succeed
            scaffold(&dir, tmpl, true).expect("force scaffold should succeed");

            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn protects_existing_instructions_before_creating_any_files() {
        for name in ["README.md", "AGENTS.md"] {
            let dir = temp_dir(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(name), "keep").unwrap();
            assert!(scaffold(&dir, Template::Cli, false).is_err());
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), "keep");
            assert!(!dir.join("rules.ax").exists());
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn rejects_unknown_template() {
        let args = vec!["some-dir".to_string(), "--template=unknown".to_string()];
        assert_eq!(command(&args), 2);
    }
}
