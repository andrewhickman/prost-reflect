#![cfg(feature = "text-format")]

use prost_reflect::{
    prost_types::{
        descriptor_proto::ExtensionRange, field_descriptor_proto::Label,
        field_descriptor_proto::Type, DescriptorProto, FieldDescriptorProto, FileDescriptorProto,
        MessageOptions, OneofDescriptorProto,
    },
    DescriptorPool, DynamicMessage, MessageDescriptor,
};

fn field(name: &str, number: i32, label: Label, ty: Type, type_name: &str) -> FieldDescriptorProto {
    FieldDescriptorProto {
        name: Some(name.to_owned()),
        number: Some(number),
        label: Some(label as i32),
        r#type: Some(ty as i32),
        type_name: (!type_name.is_empty()).then(|| type_name.to_owned()),
        ..Default::default()
    }
}

fn node() -> MessageDescriptor {
    let mut choice = field("choice", 5, Label::Optional, Type::Message, ".nesting.Node");
    choice.oneof_index = Some(0);
    let mut extension = field(
        "nested_extension",
        100,
        Label::Optional,
        Type::Message,
        ".nesting.Node",
    );
    extension.extendee = Some(".nesting.Node".to_owned());
    let file = FileDescriptorProto {
        name: Some("nesting.proto".to_owned()),
        package: Some("nesting".to_owned()),
        dependency: vec!["google/protobuf/any.proto".to_owned()],
        message_type: vec![DescriptorProto {
            name: Some("Node".to_owned()),
            field: vec![
                field("child", 1, Label::Optional, Type::Message, ".nesting.Node"),
                field(
                    "children",
                    2,
                    Label::Repeated,
                    Type::Message,
                    ".nesting.Node",
                ),
                field(
                    "entries",
                    3,
                    Label::Repeated,
                    Type::Message,
                    ".nesting.Node.MapEntry",
                ),
                field(
                    "any",
                    4,
                    Label::Optional,
                    Type::Message,
                    ".google.protobuf.Any",
                ),
                choice,
            ],
            nested_type: vec![DescriptorProto {
                name: Some("MapEntry".to_owned()),
                field: vec![
                    field("key", 1, Label::Optional, Type::String, ""),
                    field("value", 2, Label::Optional, Type::Message, ".nesting.Node"),
                ],
                options: Some(MessageOptions {
                    map_entry: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            oneof_decl: vec![OneofDescriptorProto {
                name: Some("selected".to_owned()),
                ..Default::default()
            }],
            extension_range: vec![ExtensionRange {
                start: Some(100),
                end: Some(200),
                ..Default::default()
            }],
            ..Default::default()
        }],
        extension: vec![extension],
        ..Default::default()
    };
    let mut pool = DescriptorPool::global();
    pool.add_file_descriptor_proto(file).unwrap();
    pool.get_message_by_name("nesting.Node").unwrap()
}

fn nested(field: &str, depth: usize) -> String {
    format!(
        "{}{}",
        format!("{field}{{").repeat(depth),
        "}".repeat(depth)
    )
}

fn assert_limit(desc: MessageDescriptor, input: &str) {
    let error = DynamicMessage::parse_text_format(desc, input).unwrap_err();
    assert_eq!(error.to_string(), "message nesting limit exceeded");
}

#[test]
fn message_list_oneof_and_extension_values_have_a_depth_limit() {
    let desc = node();
    for field in ["child", "children", "choice", "[nesting.nested_extension]"] {
        for depth in [63, 64] {
            DynamicMessage::parse_text_format(desc.clone(), &nested(field, depth)).unwrap();
        }
        for depth in [65, 2048] {
            assert_limit(desc.clone(), &nested(field, depth));
        }
    }
}

#[test]
fn expanded_any_values_have_a_depth_limit() {
    let desc = DescriptorPool::global()
        .get_message_by_name("google.protobuf.Any")
        .unwrap();
    for depth in [63, 64] {
        DynamicMessage::parse_text_format(
            desc.clone(),
            &nested("[type.googleapis.com/google.protobuf.Any]", depth),
        )
        .unwrap();
    }
    assert_limit(
        desc,
        &nested("[type.googleapis.com/google.protobuf.Any]", 2048),
    );
}

#[test]
fn maps_and_any_expansions_share_the_message_depth_limit() {
    let desc = node();
    let maps = |depth| {
        format!(
            "{}{}",
            "entries{key:'a' value{".repeat(depth),
            "}}".repeat(depth)
        )
    };
    DynamicMessage::parse_text_format(desc.clone(), &maps(32)).unwrap();
    assert_limit(desc.clone(), &maps(33));

    let mixed = |depth| {
        format!(
            "any{{[type.googleapis.com/nesting.Node]{{{}}}}}",
            nested("child", depth)
        )
    };
    DynamicMessage::parse_text_format(desc.clone(), &mixed(62)).unwrap();
    assert_limit(desc, &mixed(63));
}

#[test]
fn shallow_siblings_do_not_consume_each_others_depth_budget() {
    let desc = node();
    let input = format!("children:[{}]", vec!["{}"; 4096].join(","));
    let message = DynamicMessage::parse_text_format(desc.clone(), &input).unwrap();
    assert_eq!(
        message
            .get_field_by_name("children")
            .unwrap()
            .as_list()
            .unwrap()
            .len(),
        4096
    );

    let input = format!(
        "children:[{{{}}},{{{}}}]",
        nested("child", 63),
        nested("child", 63)
    );
    DynamicMessage::parse_text_format(desc, &input).unwrap();
}

#[test]
fn malformed_deep_inputs_return_errors() {
    let desc = node();
    assert!(DynamicMessage::parse_text_format(desc.clone(), &"child{".repeat(64)).is_err());
    assert_limit(desc, &"child{".repeat(65));
}

#[test]
fn merge_text_format_enforces_the_same_limit() {
    let mut message = DynamicMessage::new(node());
    message.merge_text_format(&nested("child", 64)).unwrap();
    let mut message = DynamicMessage::new(node());
    assert_eq!(
        message
            .merge_text_format(&nested("child", 65))
            .unwrap_err()
            .to_string(),
        "message nesting limit exceeded"
    );
}
