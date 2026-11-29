//! An XML file as the tree it is: each element with its attributes,
//! and what is in it one step further in.
//!
//! `roxmltree` reads the text; [`tree`] makes a [`Tree`] of it that a
//! preview draws row by row. The nodes lie in the order of the file,
//! each with how deep it is and where what is in it ends, so a preview
//! passes over a folded element in one step.

use roxmltree::NodeType;

/// An XML file as a tree.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Tree {
    /// Every node, in the order of the file.
    pub nodes: Vec<Node>,
}

/// One node of a [`Tree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// How many elements it is inside of.
    pub depth: u16,
    /// The place in [`Tree::nodes`] after the last node inside this
    /// one: the place after its own for a node with nothing in it.
    pub end: u32,
    pub kind: Kind,
}

/// What a node is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Element {
        /// Its name as the file writes it: `svg:rect`.
        name: String,
        /// Its attributes in the order of the file, after the names it
        /// gives to namespaces (`xmlns:svg`).
        attributes: Vec<(String, String)>,
        /// Its text, when text is all that is in it: `<b>this</b>`.
        text: Option<String>,
    },
    /// Text between elements.
    Text(String),
    Comment(String),
    /// A word to the program that reads the file: `<?name words?>`.
    Instruction(String),
}

/// The tree of a file has at most this many nodes; a file with more is
/// shown as text.
const MOST_NODES: u32 = 400_000;

/// How many characters of a text a node keeps.
const MOST_TEXT: usize = 400;

/// The tree that the XML `text` is, or why it is none.
pub fn tree(text: &str) -> Result<Tree, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: MOST_NODES,
        ..Default::default()
    };
    let read = roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())?;
    let mut nodes: Vec<Node> = Vec::new();
    // The elements that are open: each as the library names it, and as
    // its place in `nodes`.
    let mut open: Vec<(roxmltree::NodeId, usize)> = Vec::new();
    for node in read.root().descendants() {
        // What is not inside the last open element any more ends it.
        let inside = node.parent().map(|parent| parent.id());
        while let Some((id, at)) = open.last().copied()
            && Some(id) != inside
        {
            nodes[at].end = nodes.len() as u32;
            open.pop();
        }
        let kind = match node.node_type() {
            NodeType::Root => continue,
            NodeType::Element => Kind::Element {
                name: name(node, node.tag_name().namespace(), node.tag_name().name()),
                attributes: attributes(node),
                text: None,
            },
            NodeType::Text => {
                let text = short(node.text().unwrap_or(""));
                if text.is_empty() {
                    continue;
                }
                // The only thing in its element: it is shown in the
                // element's own row.
                let alone = node.prev_sibling().is_none() && node.next_sibling().is_none();
                if let (true, Some((_, at))) = (alone, open.last())
                    && let Kind::Element { text: of, .. } = &mut nodes[*at].kind
                {
                    *of = Some(text);
                    continue;
                }
                Kind::Text(text)
            }
            NodeType::Comment => Kind::Comment(short(node.text().unwrap_or(""))),
            NodeType::PI => match node.pi() {
                Some(pi) => Kind::Instruction(match pi.value {
                    Some(value) => format!("{} {}", pi.target, short(value)),
                    None => pi.target.to_owned(),
                }),
                None => continue,
            },
        };
        let is_element = matches!(kind, Kind::Element { .. });
        nodes.push(Node {
            depth: open.len().min(usize::from(u16::MAX)) as u16,
            end: nodes.len() as u32 + 1,
            kind,
        });
        if is_element {
            open.push((node.id(), nodes.len() - 1));
        }
    }
    for (_, at) in open {
        nodes[at].end = nodes.len() as u32;
    }
    Ok(Tree { nodes })
}

/// A name as the file writes it: with the word of its namespace before
/// it, where it has one.
fn name(node: roxmltree::Node<'_, '_>, namespace: Option<&str>, name: &str) -> String {
    match namespace.and_then(|uri| node.lookup_prefix(uri)) {
        Some(prefix) if !prefix.is_empty() => format!("{prefix}:{name}"),
        _ => name.to_owned(),
    }
}

/// The attributes of an element, after the namespaces it names itself.
fn attributes(node: roxmltree::Node<'_, '_>) -> Vec<(String, String)> {
    // What the element above knows already was named there.
    let above: Vec<_> = (node.parent_element())
        .map(|parent| parent.namespaces().collect())
        .unwrap_or_default();
    let mut all: Vec<(String, String)> = node
        .namespaces()
        .filter(|namespace| !above.contains(namespace))
        .map(|namespace| {
            let name = match namespace.name() {
                Some(prefix) => format!("xmlns:{prefix}"),
                None => "xmlns".to_owned(),
            };
            (name, namespace.uri().to_owned())
        })
        .collect();
    all.extend(node.attributes().map(|attribute| {
        (
            name(node, attribute.namespace(), attribute.name()),
            short(attribute.value()),
        )
    }));
    all
}

/// A text on one line: each run of spaces and line ends is one space,
/// and a long one is cut.
fn short(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
            count += 1;
        }
        for c in word.chars() {
            if count >= MOST_TEXT {
                out.push('…');
                return out;
            }
            out.push(c);
            count += 1;
        }
    }
    out
}

/// Whether a file called `name` that starts with `text` is XML: its
/// name ends as the name of one of the common kinds does, or it says so
/// itself in its first line.
pub fn is_xml(name: &str, text: &str) -> bool {
    const ENDINGS: &[&str] = &[
        "xml",
        "svg",
        "xsd",
        "xsl",
        "xslt",
        "rss",
        "atom",
        "plist",
        "kml",
        "gpx",
        "xhtml",
        "xaml",
        "csproj",
        "vbproj",
        "fsproj",
        "vcxproj",
        "props",
        "targets",
        "resx",
        "wsdl",
        "iml",
        "ui",
        "glade",
        "qrc",
        "fb2",
        "dae",
        "opf",
        "ncx",
        "xspf",
        "drawio",
        "xmp",
        "tmx",
        "tsx",
        "xlf",
        "xliff",
        "nuspec",
        "config",
        "manifest",
        "rdf",
        "owl",
        "mml",
        "musicxml",
        "storyboard",
        "xib",
        "jrxml",
        "fodt",
        "fods",
        "sch",
        "xul",
    ];
    if text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("<?xml")
    {
        return true;
    }
    // A name can end as XML does and be something else (`.tsx`, `.ui`,
    // `.config`): such a file has to start as XML does.
    let ending = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    ending.is_some_and(|e| ENDINGS.contains(&e.as_str())) && text.trim_start().starts_with('<')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(name: &str, attributes: &[(&str, &str)], text: Option<&str>) -> Kind {
        Kind::Element {
            name: name.into(),
            attributes: (attributes.iter())
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            text: text.map(str::to_owned),
        }
    }

    #[test]
    fn a_file_is_read_as_a_tree() {
        let text = "<?xml version=\"1.0\"?>\n<!-- A list. -->\n<list kind=\"to do\">\n  \
                    <item done=\"yes\">milk</item>\n  <item/>\n  between\n  <?sort by name?>\n</list>\n";
        let tree = tree(text).unwrap();
        let shown: Vec<_> = (tree.nodes.iter())
            .map(|node| (node.depth, node.end, node.kind.clone()))
            .collect();
        assert_eq!(
            shown,
            [
                (0, 1, Kind::Comment("A list.".into())),
                (0, 6, element("list", &[("kind", "to do")], None)),
                (1, 3, element("item", &[("done", "yes")], Some("milk"))),
                (1, 4, element("item", &[], None)),
                (1, 5, Kind::Text("between".into())),
                (1, 6, Kind::Instruction("sort by name".into())),
            ]
        );
    }

    #[test]
    fn names_keep_the_word_of_their_namespace() {
        let text = "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:x=\"http://www.w3.org/1999/xlink\">\
                    <use x:href=\"#a\" xml:space=\"preserve\"/></svg>";
        let tree = tree(text).unwrap();
        assert_eq!(
            tree.nodes[0].kind,
            element(
                "svg",
                &[
                    ("xmlns", "http://www.w3.org/2000/svg"),
                    ("xmlns:x", "http://www.w3.org/1999/xlink"),
                ],
                None
            )
        );
        assert_eq!(
            tree.nodes[1].kind,
            element("use", &[("x:href", "#a"), ("xml:space", "preserve")], None)
        );
    }

    #[test]
    fn text_is_put_on_one_line_and_a_long_one_is_cut() {
        let text = format!("<a>one\n   two<![CDATA[ <three> ]]>{}</a>", "x".repeat(500));
        let tree = tree(&text).unwrap();
        let Kind::Element {
            text: Some(text), ..
        } = &tree.nodes[0].kind
        else {
            panic!("an element with text")
        };
        assert!(text.starts_with("one two <three> xxx"), "{text}");
        assert_eq!(text.chars().count(), MOST_TEXT + 1);
        assert!(text.ends_with('…'));
    }

    #[test]
    fn what_is_not_xml_says_why() {
        let said = tree("<a><b></a>").unwrap_err();
        assert!(said.contains("expected"), "{said}");
        assert!(tree("just words").is_err());
    }

    #[test]
    fn xml_is_told_by_name_and_by_its_first_line() {
        assert!(is_xml("drawing.SVG", "<svg/>"));
        assert!(is_xml("pom.xml", "  <project>"));
        assert!(is_xml("feed", "\u{feff}<?xml version=\"1.0\"?><rss/>"));
        assert!(!is_xml("page.html", "<html>"));
        assert!(!is_xml("App.tsx", "import React from 'react';"));
        assert!(!is_xml("notes.xml", "not xml at all"));
    }
}
