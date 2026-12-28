use std::{fs, process::Command};

fn invoke(tag: &str, source: &str, command: &str) -> std::process::Output {
    let dir = std::env::temp_dir().join(format!("axiom-json-{}-{tag}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("case.ax"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .current_dir(&dir)
        .args([
            command,
            "case.ax",
            "--profile=verified-release",
            "--format=json",
        ])
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    output
}

#[test]
fn boundary_round_trip_preserves_nested_records_numbers_and_absence() {
    let out = invoke(
        "roundtrip",
        r#"
@boundary(json)
struct Optional { flag: Option[Bool] }
type Present = Option[Bool] where (is_some(self));
@boundary(json)
struct Required { flag: Present }
@boundary(json)
struct Reading { value: U64, flags: List[Bool] }
@boundary(json)
struct Packet { data: List[Reading], counts: List[List[U64]], hint: Option[U32], signed: List[Option[I64]] }
@test
fn roundtrip() -> Unit {
    assert(is_err(Optional_parse_json(str_to_bytes("[]"))));
    assert(is_ok(Optional_parse_json(str_to_bytes("{}"))));
    assert(is_ok(Optional_parse_json(str_to_bytes("{\"flag\":null}"))));
    assert(is_err(Required_parse_json(str_to_bytes("{}"))));
    assert(is_ok(Required_parse_json(str_to_bytes("{\"flag\":false}"))));
    let raw = str_to_bytes("{\"data\":[{\"value\":18446744073709551615,\"flags\":[true,false]}],\"counts\":[[9,10]],\"hint\":7,\"signed\":[-9,null]}");
    let parsed = Packet_parse_json(raw);
    assert(is_ok(parsed));
    let encoded = Packet_to_json(unwrap_ok(parsed));
    assert(encoded == "{\"counts\":[[9,10]],\"data\":[{\"flags\":[true,false],\"value\":18446744073709551615}],\"hint\":7,\"signed\":[-9,null]}");
    let restored = Packet_parse_json(str_to_bytes(encoded));
    assert(is_ok(restored));
    assert(Packet_to_json(unwrap_ok(restored)) == encoded);
    return ();
}
"#,
        "test",
    );
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn unsupported_json_shapes_fail_at_check_time() {
    for (i, ty) in [
        "Map[Str, U64]",
        "List[Option[Internal]]",
        "Result[U64, Str]",
        "Option[Option[Bool]]",
    ]
    .iter()
    .enumerate()
    {
        let src = format!(
            "struct Internal {{ x: U64 }}
@boundary(json) struct Payload {{ item: {ty} }}
pub fn ok(x: Bool) -> Bool = x;"
        );
        let out = invoke(&i.to_string(), &src, "check");
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["id"] == "AX-TYPE-017"
                    && d["location"]["line"] == 2
                    && d["suggested_fix_kind"] == "use_json_boundary_type"),
            "{report}"
        );
    }
}
