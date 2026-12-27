use prost_reflect::{prost::Message, prost_types::Any, DescriptorPool, DynamicMessage};

const ANY_NAME: &str = "google.protobuf.Any";
const ANY_URL: &str = "type.googleapis.com/google.protobuf.Any";

fn nested_any(depth: usize) -> DynamicMessage {
    let mut value = Vec::new();
    for _ in 0..depth {
        value = Any {
            type_url: ANY_URL.to_owned(),
            value,
        }
        .encode_to_vec();
    }
    DynamicMessage::decode(
        DescriptorPool::global()
            .get_message_by_name(ANY_NAME)
            .unwrap(),
        value.as_slice(),
    )
    .unwrap()
}

fn length_delimited(value: &[u8]) -> Vec<u8> {
    let mut result = vec![10];
    let mut len = value.len();
    while len >= 128 {
        result.push((len as u8 & 127) | 128);
        len >>= 7;
    }
    result.push(len as u8);
    result.extend_from_slice(value);
    result
}

fn nested_unknown(depth: usize) -> Vec<u8> {
    let mut value = vec![8, 0];
    for _ in 0..depth {
        value = length_delimited(&value);
    }
    value
}

fn message_delimiters(output: &str) -> usize {
    let mut quoted = false;
    let mut escaped = false;
    let mut count = 0;
    for ch in output.chars() {
        if escaped {
            escaped = false;
        } else if quoted && ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            quoted = !quoted;
        } else if !quoted && ch == '{' {
            count += 1;
        }
    }
    count
}

#[test]
fn shallow_any_format_is_preserved() {
    assert_eq!(nested_any(0).to_string(), "");
    assert_eq!(nested_any(1).to_string(), format!("[{ANY_URL}]{{}}"));
    assert_eq!(
        nested_any(2).to_string(),
        format!("[{ANY_URL}]{{[{ANY_URL}]{{}}}}")
    );
    assert_eq!(
        format!("{:#}", nested_any(2)),
        format!("[{ANY_URL}] {{\n  [{ANY_URL}] {{}}\n}}")
    );
}

#[test]
fn any_expansion_stops_at_the_documented_limit() {
    for depth in [63, 64, 65, 2048] {
        let message = nested_any(depth);
        for pretty in [false, true] {
            let output = if pretty {
                format!("{message:#}")
            } else {
                message.to_string()
            };
            assert_eq!(
                output.matches("[type.googleapis.com/").count(),
                depth.min(64)
            );
            assert_eq!(output.contains("type_url:"), depth > 64);
            assert_eq!(output.contains("value:"), depth > 65);
        }
    }
}

#[test]
fn unknown_field_inference_stops_at_the_documented_limit() {
    let desc = DescriptorPool::global()
        .get_message_by_name("google.protobuf.Empty")
        .unwrap();
    for depth in [1, 63, 64, 65, 8192] {
        let bytes = nested_unknown(depth);
        let message = DynamicMessage::decode(desc.clone(), bytes.as_slice()).unwrap();
        // Default message formatting continues to suppress unknown fields.
        assert_eq!(message.to_string(), "");
        let field = message.unknown_fields().next().unwrap();
        assert_eq!(message_delimiters(&field.to_string()), depth.min(64));
        assert_eq!(message_delimiters(&format!("{field:#}")), depth.min(64));
    }
}

#[test]
fn unknown_groups_and_inferred_messages_share_the_limit() {
    let mut bytes = nested_unknown(40);
    for _ in 0..40 {
        let mut group = vec![11];
        group.extend_from_slice(&bytes);
        group.push(12);
        bytes = group;
    }
    let field = prost_reflect::UnknownField::decode(
        &mut bytes.as_slice(),
        prost_reflect::prost::encoding::DecodeContext::default(),
    )
    .unwrap();
    let output = field.to_string();
    // Forty groups leave twenty-four inferred sets in the shared budget.
    assert_eq!(message_delimiters(&output), 64);
    assert!(output.contains('"'));
}

#[cfg(feature = "text-format")]
#[test]
fn bounded_any_format_preserves_the_complete_payload() {
    for depth in [1, 64, 65, 128] {
        let message = nested_any(depth);
        for pretty in [false, true] {
            let output = message.to_text_format_with_options(
                &prost_reflect::text_format::FormatOptions::new().pretty(pretty),
            );
            let decoded = DynamicMessage::parse_text_format(
                DescriptorPool::global()
                    .get_message_by_name(ANY_NAME)
                    .unwrap(),
                &output,
            )
            .unwrap();
            assert_eq!(decoded.encode_to_vec(), message.encode_to_vec());
        }
    }
}

#[cfg(feature = "text-format")]
#[test]
fn sibling_expansions_have_independent_depth_budgets() {
    let mut body = nested_unknown(64);
    body.extend_from_slice(&nested_unknown(64));
    let bytes = length_delimited(&body);
    let message = DynamicMessage::decode(
        DescriptorPool::global()
            .get_message_by_name("google.protobuf.Empty")
            .unwrap(),
        bytes.as_slice(),
    )
    .unwrap();
    let output = message.to_text_format_with_options(
        &prost_reflect::text_format::FormatOptions::new().skip_unknown_fields(false),
    );
    assert_eq!(message_delimiters(&output), 1 + 2 * 63);
}

#[cfg(feature = "text-format")]
#[test]
fn any_and_unknown_field_expansions_share_the_limit() {
    let mut bytes = Any {
        type_url: "type.googleapis.com/google.protobuf.Empty".to_owned(),
        value: nested_unknown(96),
    }
    .encode_to_vec();
    for _ in 0..32 {
        bytes = Any {
            type_url: ANY_URL.to_owned(),
            value: bytes,
        }
        .encode_to_vec();
    }
    let message = DynamicMessage::decode(
        DescriptorPool::global()
            .get_message_by_name(ANY_NAME)
            .unwrap(),
        bytes.as_slice(),
    )
    .unwrap();
    let output = message.to_text_format_with_options(
        &prost_reflect::text_format::FormatOptions::new().skip_unknown_fields(false),
    );
    assert_eq!(output.matches("[type.googleapis.com/").count(), 33);
    assert_eq!(message_delimiters(&output), 64);
}
