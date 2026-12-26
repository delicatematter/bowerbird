//! XML-RPC, the one language every rTorrent speaks: a call out, and an answer in as JSON.

use std::fmt::Write as _;

use markup5ever_rcdom::{Handle, NodeData, RcDom};
use serde_json::{Map, Value};
use xml5ever::driver::{XmlParseOpts, parse_document};
use xml5ever::tendril::TendrilSink as _;

use crate::client_text::base64;

pub(crate) enum Param<'a> {
    Text(&'a str),
    Data(&'a [u8]),
    /// For `system.multicall`: each method and its parameters.
    Calls(&'a [(&'a str, Vec<&'a str>)]),
}

/// What rTorrent answers for a call it cannot do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Fault(pub String);

pub(crate) fn call(method: &str, params: &[Param<'_>]) -> String {
    let mut xml = format!(
        r#"<?xml version="1.0"?><methodCall><methodName>{}</methodName><params>"#,
        escaped(method)
    );
    for param in params {
        xml.push_str("<param><value>");
        match param {
            Param::Text(text) => string(&mut xml, text),
            Param::Data(bytes) => {
                let _ = write!(xml, "<base64>{}</base64>", base64(bytes));
            }
            Param::Calls(calls) => {
                xml.push_str("<array><data>");
                for (method, params) in *calls {
                    xml.push_str("<value><struct><member><name>methodName</name><value>");
                    string(&mut xml, method);
                    xml.push_str(
                        "</value></member><member><name>params</name><value><array><data>",
                    );
                    for param in params {
                        xml.push_str("<value>");
                        string(&mut xml, param);
                        xml.push_str("</value>");
                    }
                    xml.push_str("</data></array></value></member></struct></value>");
                }
                xml.push_str("</data></array>");
            }
        }
        xml.push_str("</value></param>");
    }
    xml.push_str("</params></methodCall>");
    xml
}

fn string(xml: &mut String, text: &str) {
    // Always named: rTorrent 0.16 refuses a value with no type.
    let _ = write!(xml, "<string>{}</string>", escaped(text));
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "&#13;")
}

/// Values nested deeper are no answer: rTorrent's go four deep.
const MAX_NESTING: usize = 32;

/// The value or the fault in `body`; `None` when it is no answer to a call.
pub(crate) fn answer(body: &[u8]) -> Option<Result<Value, Fault>> {
    // XML reads a bare one as a line feed, and a file's name can hold it.
    let text = String::from_utf8_lossy(body).replace('\r', "&#13;");
    let dom = parse_document(RcDom::default(), XmlParseOpts::default()).one(text);
    let response = child(&dom.document, "methodResponse")?;
    if let Some(fault) = child(&response, "fault") {
        return Some(Err(fault_of(&value(&child(&fault, "value")?, 0)?)?));
    }
    let param = child(&child(&response, "params")?, "param")?;
    Some(Ok(value(&child(&param, "value")?, 0)?))
}

/// The answers to [`Param::Calls`], in order; `None` when `answer` is not that.
pub(crate) fn answers(answer: Value) -> Option<Vec<Result<Value, Fault>>> {
    let Value::Array(answers) = answer else {
        return None;
    };
    let one = |answer| match answer {
        Value::Array(mut one) => one.pop().map(Ok),
        fault => fault_of(&fault).map(Err),
    };
    answers.into_iter().map(one).collect()
}

fn fault_of(value: &Value) -> Option<Fault> {
    Some(Fault(value["faultString"].as_str()?.to_owned()))
}

/// What a `<value>` holds.
fn value(node: &Handle, nested: usize) -> Option<Value> {
    if nested > MAX_NESTING {
        return None;
    }
    let Some(typed) = children(node).next() else {
        return Some(text(node).into());
    };
    Some(match name(&typed)?.as_str() {
        "string" => text(&typed).into(),
        "i4" | "i8" | "int" => text(&typed).trim().parse::<i64>().ok()?.into(),
        "array" => {
            let data = child(&typed, "data")?;
            let values = children(&data).map(|one| value(&one, nested + 1));
            Value::Array(values.collect::<Option<_>>()?)
        }
        "struct" => {
            let member = |member: Handle| {
                let name = text(&child(&member, "name")?);
                Some((name, value(&child(&member, "value")?, nested + 1)?))
            };
            let members = children(&typed).map(member);
            Value::Object(members.collect::<Option<Map<_, _>>>()?)
        }
        _ => return None,
    })
}

fn name(node: &Handle) -> Option<String> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.to_string()),
        _ => None,
    }
}

/// The elements right under `node`.
fn children(node: &Handle) -> impl Iterator<Item = Handle> {
    let children = node.children.borrow().clone();
    children.into_iter().filter(|one| name(one).is_some())
}

fn child(node: &Handle, called: &str) -> Option<Handle> {
    children(node).find(|one| name(one).is_some_and(|name| name == called))
}

fn text(node: &Handle) -> String {
    let children = node.children.borrow();
    let texts = children.iter().filter_map(|one| match &one.data {
        NodeData::Text { contents } => Some(contents.borrow().to_string()),
        _ => None,
    });
    texts.collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn answered(value: &str) -> Option<Result<Value, Fault>> {
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<methodResponse>\r\n<params>\r\n\
             <param>{value}</param>\r\n</params>\r\n</methodResponse>\r\n"
        );
        answer(xml.as_bytes())
    }

    #[test]
    fn an_answer_reads_as_json_in_either_versions_writing() {
        for (xml, read) in [
            ("<value><string>a &amp; b</string></value>", json!("a & b")),
            ("<value><string>a\rb</string></value>", json!("a\rb")),
            ("<value>untyped</value>", json!("untyped")),
            ("<value><string/></value>", json!("")),
            ("<value><i4>-1</i4></value>", json!(-1)),
            (
                "<value><array><data>\r\n<value><i8>5000000000</i8></value>\r\n<value>\
                 <array><data/></array></value></data></array></value>",
                json!([5_000_000_000_i64, []]),
            ),
        ] {
            assert_eq!(answered(xml), Some(Ok(read)), "{xml}");
        }
        assert_eq!(answered("<value><i8>x</i8></value>"), None);
        let deep = |deep| {
            let (open, close) = ("<value><array><data>", "</data></array></value>");
            answered(&[open.repeat(deep), close.repeat(deep)].concat())
        };
        assert!(deep(8).is_some());
        assert_eq!(deep(1_000), None);
        assert_eq!(answer(b"<html><body>502</body></html>"), None);
        assert_eq!(answer(b""), None);
    }

    #[test]
    fn a_text_reaches_rtorrent_as_it_is() {
        let given = "a&b=<c>&amp;\rd";
        let xml = call("x", &[Param::Text(given)]);
        let sent = xml.split_once("<param>").unwrap().1;
        let value = sent.split_once("</param>").unwrap().0;
        assert_eq!(answered(value), Some(Ok(json!(given))));
    }
}
