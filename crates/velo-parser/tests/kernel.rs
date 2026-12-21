use velo_parser::parse;

#[test]
fn kernel_workgroups_survive_parsing() {
    let file = parse("@kernel\nfn a():\n    return\n@kernel(workgroup = [16, 1_6, 1])\npub fn b():\n    return\n").unwrap();
    assert_eq!(file.items[0].attrs.kernel, Some([64, 1, 1]));
    assert_eq!(file.items[1].attrs.kernel, Some([16, 16, 1]));
    assert!(file.items[1].public);
}

#[test]
fn kernel_decorator_requires_a_unique_synchronous_entry_and_three_dimensions() {
    for decorator in [
        "@kernel(workgroup=[1,2])",
        "@kernel(group=[1,2,3])",
        "@kernel(workgroup=1)",
        "@kernel(workgroup=[1,2,3,4])",
        "@kernel(workgroup=[1,2,3.5])",
        "@kernel\n@kernel",
        "@kernel\n@inline",
        "@export(\"name\")\n@kernel",
    ] {
        assert!(
            parse(&format!("{decorator}\nfn k():\n    return\n")).is_err(),
            "{decorator}"
        );
    }
    for s in [
        "async fn k():\n    return",
        "struct T:\n    x: Int",
        "const x: Int = 1",
    ] {
        assert!(parse(&format!("@kernel\n{s}\n")).is_err(), "{s}");
    }
}
