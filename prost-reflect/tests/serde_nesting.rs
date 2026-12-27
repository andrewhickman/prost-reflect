#![cfg(feature = "serde")]

use std::collections::{BTreeMap, HashMap};

use prost_reflect::{
    prost::Message,
    prost_types::{
        field_descriptor_proto::{Label, Type},
        Any, DescriptorProto, FieldDescriptorProto, FileDescriptorProto, MessageOptions,
    },
    DescriptorPool, DynamicMessage, MapKey, MessageDescriptor, SerializeOptions, Value,
};

const ANY_URL: &str = "type.googleapis.com/google.protobuf.Any";
const EMPTY_URL: &str = "type.googleapis.com/google.protobuf.Empty";

fn nested_any(depth: usize) -> DynamicMessage {
    let mut bytes = Any {
        type_url: EMPTY_URL.to_owned(),
        value: Vec::new(),
    }
    .encode_to_vec();
    for _ in 0..depth {
        bytes = Any {
            type_url: ANY_URL.to_owned(),
            value: bytes,
        }
        .encode_to_vec();
    }
    DynamicMessage::decode(
        DescriptorPool::global()
            .get_message_by_name("google.protobuf.Any")
            .unwrap(),
        bytes.as_slice(),
    )
    .unwrap()
}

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
    let mut pool = DescriptorPool::global();
    pool.add_file_descriptor_proto(FileDescriptorProto {
        name: Some("serialization_nesting.proto".to_owned()),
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
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap();
    pool.get_message_by_name("nesting.Node").unwrap()
}

fn nested_nodes(field: &str, depth: usize) -> DynamicMessage {
    let desc = node();
    let mut message = DynamicMessage::new(desc.clone());
    for _ in 0..depth {
        let value = match field {
            "child" => Value::Message(message),
            "children" => Value::List(vec![Value::Message(message)]),
            "entries" => Value::Map(HashMap::from([(
                MapKey::String("a".to_owned()),
                Value::Message(message),
            )])),
            _ => unreachable!(),
        };
        message = DynamicMessage::new(desc.clone());
        message.set_field_by_name(field, value);
    }
    message
}

fn assert_limit(message: &DynamicMessage) {
    assert_eq!(
        serde_json::to_string(message).unwrap_err().to_string(),
        "message serialization nesting limit exceeded"
    );
}

#[test]
fn shallow_any_json_is_preserved() {
    assert_eq!(
        serde_json::to_string(&nested_any(0)).unwrap(),
        format!(r#"{{"@type":"{EMPTY_URL}","value":{{}}}}"#)
    );
    assert_eq!(
        serde_json::to_string(&nested_any(1)).unwrap(),
        format!(r#"{{"@type":"{ANY_URL}","value":{{"@type":"{EMPTY_URL}","value":{{}}}}}}"#)
    );
}

#[test]
fn nested_any_returns_an_error_before_unbounded_expansion() {
    // The root Any and its Empty payload occupy two of the sixty-four levels.
    serde_json::to_string(&nested_any(62)).unwrap();
    assert_limit(&nested_any(63));
    assert_limit(&nested_any(2048));
}

#[test]
fn messages_lists_and_maps_share_the_budget() {
    serde_json::to_string(&nested_nodes("child", 63)).unwrap();
    assert_limit(&nested_nodes("child", 64));
    for field in ["children", "entries"] {
        serde_json::to_string(&nested_nodes(field, 31)).unwrap();
        assert_limit(&nested_nodes(field, 32));
    }

    let desc = node();
    let mut message = DynamicMessage::new(desc.clone());
    message.set_field_by_name("any", Value::Message(nested_any(61)));
    serde_json::to_string(&message).unwrap();
    let mut message = DynamicMessage::new(desc);
    message.set_field_by_name("any", Value::Message(nested_any(62)));
    assert_limit(&message);
}

#[test]
fn shallow_siblings_do_not_consume_each_others_budget() {
    let desc = node();
    let mut message = DynamicMessage::new(desc.clone());
    message.set_field_by_name(
        "children",
        Value::List(vec![Value::Message(DynamicMessage::new(desc)); 4096]),
    );
    let json: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&message).unwrap()).unwrap();
    assert_eq!(json["children"].as_array().unwrap().len(), 4096);
}

#[test]
fn options_can_be_reused_after_a_depth_error() {
    let options = SerializeOptions::new();
    let mut serializer = serde_json::Serializer::new(Vec::new());
    assert!(nested_any(2048)
        .serialize_with_options(&mut serializer, &options)
        .is_err());
    let mut serializer = serde_json::Serializer::new(Vec::new());
    nested_any(1)
        .serialize_with_options(&mut serializer, &options)
        .unwrap();
    assert_eq!(
        serializer.into_inner(),
        serde_json::to_vec(&nested_any(1)).unwrap()
    );
}

#[test]
fn bounded_any_json_roundtrips_without_changing_wire_contents() {
    for depth in [0, 1, 62] {
        let message = nested_any(depth);
        let json = serde_json::to_string(&message).unwrap();
        let mut deserializer = serde_json::Deserializer::from_str(&json);
        let decoded = DynamicMessage::deserialize(
            DescriptorPool::global()
                .get_message_by_name("google.protobuf.Any")
                .unwrap(),
            &mut deserializer,
        )
        .unwrap();
        deserializer.end().unwrap();
        assert_eq!(decoded.encode_to_vec(), message.encode_to_vec());
    }
}

#[test]
fn well_known_struct_and_list_values_inherit_the_budget() {
    for list_depth in [30, 31] {
        let mut value = prost_reflect::prost_types::Value {
            kind: Some(prost_reflect::prost_types::value::Kind::StringValue(
                "leaf".to_owned(),
            )),
        };
        for _ in 0..list_depth {
            value = prost_reflect::prost_types::Value {
                kind: Some(prost_reflect::prost_types::value::Kind::ListValue(
                    prost_reflect::prost_types::ListValue {
                        values: vec![value],
                    },
                )),
            };
        }
        let payload = prost_reflect::prost_types::Struct {
            fields: BTreeMap::from([("x".to_owned(), value)]),
        };
        let any = Any {
            type_url: "type.googleapis.com/google.protobuf.Struct".to_owned(),
            value: payload.encode_to_vec(),
        };
        let any = DynamicMessage::decode(
            DescriptorPool::global()
                .get_message_by_name("google.protobuf.Any")
                .unwrap(),
            any.encode_to_vec().as_slice(),
        )
        .unwrap();
        let desc = node();
        let mut message = DynamicMessage::new(desc.clone());
        message.set_field_by_name("any", Value::Message(any));
        for _ in 0..30 {
            let mut parent = DynamicMessage::new(desc.clone());
            parent.set_field_by_name("child", Value::Message(message));
            message = parent;
        }
        if list_depth == 30 {
            serde_json::to_string(&message).unwrap();
        } else {
            assert_limit(&message);
        }
    }
}
