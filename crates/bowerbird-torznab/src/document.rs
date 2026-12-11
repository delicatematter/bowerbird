use roxmltree::{Document, Node, ParsingOptions};

use crate::torznab_error::TorznabError;

pub(crate) fn parse(xml: &str) -> Result<Document<'_>, TorznabError> {
    let options = ParsingOptions {
        // Some Indexers send a DOCTYPE; roxmltree refuses one unless allowed.
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    Ok(Document::parse_with_options(
        xml.trim_start_matches('\u{feff}'),
        options,
    )?)
}

/// The root element when it is `expected`; a Newznab `<error>` root becomes `Refused`.
pub(crate) fn root<'a, 'input>(
    document: &'a Document<'input>,
    expected: &str,
) -> Result<Node<'a, 'input>, TorznabError> {
    let root = document.root_element();
    if root.tag_name().name() == expected {
        return Ok(root);
    }
    Err(refusal(document)
        .unwrap_or_else(|| TorznabError::UnexpectedRoot(root.tag_name().name().to_owned())))
}

/// `Refused` when the root is a Newznab `<error>`.
pub(crate) fn refusal(document: &Document<'_>) -> Option<TorznabError> {
    let root = document.root_element();
    (root.tag_name().name() == "error").then(|| TorznabError::Refused {
        code: root
            .attribute("code")
            .and_then(|code| code.parse().ok())
            .unwrap_or_default(),
        description: root.attribute("description").unwrap_or_default().to_owned(),
    })
}

/// Child elements by local name, whatever their namespace.
pub(crate) fn children<'a, 'input: 'a>(
    node: Node<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

/// The trimmed text of the first child element called `name`, if not empty.
pub(crate) fn child_text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
        .and_then(|child| child.text())
        .map(str::trim)
        .filter(|text| !text.is_empty())
}
