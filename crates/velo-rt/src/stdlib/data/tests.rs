use super::*;

// An owning handle in these tests has the same lifetime as a Velo local variable.
struct Handle(i64);
impl Handle {
    fn text(value: &str) -> Self {
        Self(string(value).unwrap())
    }
    fn ints(values: &[i64]) -> Self {
        Self(words(values.to_vec(), false).unwrap())
    }
    fn as_str(&self) -> &str {
        text(self.0).unwrap()
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        release(self.0);
    }
}

#[test]
fn unicode_boundaries_and_embedded_nuls_survive_split_join() {
    let source = Handle::text("β🙂\0字🙂");
    let separator = Handle::text("🙂");
    // SAFETY: strings and the resulting Vec[String] outlive all reads.
    unsafe {
        let parts = Handle(velo_std_str_split(source.0, separator.0));
        let chunks = items(parts.0).unwrap();
        assert_eq!(chunks.len(), 3);
        assert_eq!(text(chunks[1]).unwrap(), "\0字");
        assert_eq!(text(chunks[2]).unwrap(), "");
        let joined = Handle(velo_std_str_join(parts.0, separator.0));
        assert_eq!(joined.as_str(), source.as_str());
        assert_eq!(velo_std_str_char_len(source.0), 5);
        assert_eq!(velo_std_str_find(source.0, separator.0), 2);
        assert_eq!(velo_std_str_rfind(source.0, separator.0), 10);
    }
}

#[test]
fn bytes_are_range_checked_before_hashing_and_encoding() {
    let valid = Handle::ints(&[0, 128, 255]);
    let negative = Handle::ints(&[0, -1]);
    let too_large = Handle::ints(&[256]);
    assert_eq!(as_bytes(valid.0).unwrap().unwrap(), vec![0, 128, 255]);
    assert!(
        as_bytes(negative.0)
            .unwrap()
            .unwrap_err()
            .contains("index 1")
    );
    assert!(as_bytes(too_large.0).unwrap().unwrap_err().contains("256"));
}

#[test]
fn sha256_known_multi_block_input() {
    let input = Handle::text(&"a".repeat(1_000_000));
    // SAFETY: input borrows a live immutable VeloStr.
    let hash = Handle(unsafe { velo_std_sha256(input.0) });
    assert_eq!(
        hash.as_str(),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn replacement_supports_named_captures_and_zero_width_matches() {
    let re = Handle(owned(Regex::new(r"(?P<word>\p{Letter}+)").unwrap()).unwrap());
    let empty = Handle(owned(Regex::new("").unwrap()).unwrap());
    let input = Handle::text("乐 42 word");
    let template = Handle::text("[$word]");
    // SAFETY: wrappers receive borrowed compiled regexes and strings.
    unsafe {
        let out = Handle(velo_std_regex_replace(re.0, input.0, template.0));
        assert_eq!(out.as_str(), "[乐] 42 [word]");
        let boundaries = Handle(velo_std_regex_all(empty.0, input.0));
        assert_eq!(
            items(boundaries.0).unwrap().len(),
            input.as_str().chars().count() + 1
        );
    }
}

#[test]
fn json_writes_preserve_snapshots_even_when_aliasing_the_source() {
    let array = Handle(json(Json::Array(Vec::new())).unwrap());
    let doc = Handle(json(Json::Object(Default::default())).unwrap());
    assert_eq!(insert(doc.0, Some("before"), array.0).unwrap(), 1);
    assert_eq!(insert(array.0, None, array.0).unwrap(), 1);
    assert_eq!(insert(doc.0, Some("after"), array.0).unwrap(), 1);
    assert_eq!(insert(doc.0, None, array.0).unwrap(), 0);
    assert_eq!(
        inspect(doc.0, Json::to_string).unwrap(),
        r#"{"after":[[]],"before":[]}"#
    );
}

#[test]
fn building_json_cannot_exceed_the_parser_depth_limit() {
    let mut value = Json::Null;
    for _ in 0..127 {
        value = Json::Array(vec![value]);
    }
    let root = Handle(json(Json::Array(Vec::new())).unwrap());
    let subtree = Handle(json(value).unwrap());
    assert!(insert(root.0, None, subtree.0).is_err());
    assert_eq!(inspect(root.0, Json::to_string).unwrap(), "[]");
}
