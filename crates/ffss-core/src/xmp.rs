//! The notes of an XMP packet that ffss reads and writes: the stars of
//! a photo, its colour label, its title, its description and its
//! keywords. XMP is the text that programs for photos keep about a
//! photo, in a file beside it (`sidecar.rs`) or inside it.
//!
//! A packet is XML: under `rdf:RDF` one or more `rdf:Description`, and
//! what is known about the photo as their attributes or as elements in
//! them. The stars are `xmp:Rating`, from 1 to 5, 0 for none and -1 for
//! a photo that is rejected, as Adobe Bridge writes it and the others
//! read it. The label is `xmp:Label`. The title and the description
//! are `dc:title` and `dc:description`, each a list of the same text in
//! several languages (`rdf:Alt`), of which the one marked `x-default`
//! counts; the keywords are the entries of `dc:subject` (`rdf:Bag`).
//! The people in a photo are only read ([`people`]): the entries of
//! `Iptc4xmpExt:PersonInImage`, and the names of the faces that
//! digiKam, Lightroom and Picasa mark (`mwg-rs:Name` of a region of the
//! type Face) or that the programs of Microsoft do
//! (`MPReg:PersonDisplayName`).
//!
//! **A packet that is written keeps every byte that is not the note
//! that changes** ([`set`]): the other programs keep much more in it
//! than ffss knows, as the steps of an edit, and none of that may be
//! lost or even moved. So the text is not read into a tree and written
//! out again: the tree only says where in the text a note is, and the
//! text is changed there.
//!
//! This is the only module beside `preview/xml.rs` that names
//! `roxmltree`.

use std::ops::Range;

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const IPTC_EXT: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
const REGIONS: &str = "http://www.metadataworkinggroup.com/schemas/regions/";
const MS_REGION: &str = "http://ns.microsoft.com/photo/1.2/t/Region#";

/// The notes of a packet that ffss knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notes {
    /// The stars: 1 to 5, 0 for none, -1 for rejected. None where the
    /// packet does not say.
    pub rating: Option<i8>,
    pub label: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub keywords: Vec<String>,
}

impl Notes {
    /// Each note as it is written, in the order they are shown in.
    pub fn fields(&self) -> [Field; 5] {
        [
            Field::Rating(self.rating.unwrap_or(0)),
            Field::Label(self.label.clone().unwrap_or_default()),
            Field::Title(self.title.clone().unwrap_or_default()),
            Field::Description(self.description.clone().unwrap_or_default()),
            Field::Keywords(self.keywords.clone()),
        ]
    }

    /// The notes with `field` in place of what they said of it.
    pub fn with(mut self, field: &Field) -> Notes {
        let text = |text: &String| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        match field {
            Field::Rating(stars) => self.rating = Some((*stars).clamp(-1, 5)),
            Field::Label(label) => self.label = text(label),
            Field::Title(title) => self.title = text(title),
            Field::Description(description) => self.description = text(description),
            Field::Keywords(keywords) => {
                self.keywords = keywords.iter().filter_map(text).collect();
            }
        }
        self
    }

    /// Whether two packets say the same, where a packet that says
    /// nothing of the stars says none.
    pub fn same(&self, other: &Notes) -> bool {
        self.rating.unwrap_or(0) == other.rating.unwrap_or(0)
            && self.label == other.label
            && self.title == other.title
            && self.description == other.description
            && self.keywords == other.keywords
    }
}

/// One note to write.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Field {
    Rating(i8),
    /// Empty for none.
    Label(String),
    Title(String),
    Description(String),
    Keywords(Vec<String>),
}

/// How a note lies in a packet.
enum Shape {
    /// A text: an attribute of a description, or an element in it.
    Plain(String),
    /// A text for each language, of which ffss writes the usual one.
    Alt(String),
    /// A list of texts.
    Bag(Vec<String>),
}

impl Field {
    /// The namespace and the name of the note, and what it holds. A
    /// list or a text that is empty is not written at all.
    fn lies(&self) -> (&'static str, &'static str, Option<Shape>) {
        let text = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        match self {
            Field::Rating(stars) => {
                let stars = (*stars).clamp(-1, 5).to_string();
                (XMP, "Rating", Some(Shape::Plain(stars)))
            }
            Field::Label(label) => (XMP, "Label", text(label).map(Shape::Plain)),
            Field::Title(title) => (DC, "title", text(title).map(Shape::Alt)),
            Field::Description(said) => (DC, "description", text(said).map(Shape::Alt)),
            Field::Keywords(keywords) => {
                let keywords: Vec<String> = keywords.iter().filter_map(|k| text(k)).collect();
                let bag = (!keywords.is_empty()).then_some(Shape::Bag(keywords));
                (DC, "subject", bag)
            }
        }
    }
}

/// A packet that says nothing yet, for a file that had none.
pub fn empty() -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n \
         <rdf:RDF xmlns:rdf=\"{RDF}\">\n  \
         <rdf:Description rdf:about=\"\" xmlns:xmp=\"{XMP}\" xmlns:dc=\"{DC}\"/>\n \
         </rdf:RDF>\n\
         </x:xmpmeta>\n\
         <?xpacket end=\"w\"?>\n"
    )
}

/// The descriptions of a packet: the elements that hold its notes.
fn descriptions<'a, 'input>(
    doc: &'a roxmltree::Document<'input>,
) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> {
    doc.descendants()
        .filter(|node| node.has_tag_name((RDF, "Description")))
}

/// The element named `name` in the namespace `ns` in a description.
fn element<'a, 'input>(
    doc: &'a roxmltree::Document<'input>,
    ns: &str,
    name: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    descriptions(doc)
        .flat_map(|description| description.children())
        .find(|node| node.has_tag_name((ns, name)))
}

/// The notes of the packet `text`. None when it is no XML, or has no
/// description.
pub fn read(text: &str) -> Option<Notes> {
    let doc = roxmltree::Document::parse(text).ok()?;
    descriptions(&doc).next()?;
    let said = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    // A plain note: an attribute of a description, or an element.
    let plain = |ns: &str, name: &str| {
        (descriptions(&doc).find_map(|description| description.attribute((ns, name))))
            .or_else(|| element(&doc, ns, name)?.text())
            .and_then(said)
    };
    // The entries of the list in a note, each with its language.
    let entries = |ns: &str, name: &str| -> Vec<(Option<&str>, String)> {
        let Some(node) = element(&doc, ns, name) else {
            return Vec::new();
        };
        let entries: Vec<_> = (node.descendants())
            .filter(|entry| entry.has_tag_name((RDF, "li")))
            .filter_map(|entry| Some((entry.attribute((XML, "lang")), said(entry.text()?)?)))
            .collect();
        match entries.is_empty() {
            // Written without a list, as some programs do.
            true => (node.text().and_then(said).into_iter())
                .map(|text| (None, text))
                .collect(),
            false => entries,
        }
    };
    let usual = |ns: &str, name: &str| {
        let mut entries = entries(ns, name);
        let at = (entries.iter()).position(|(lang, _)| *lang == Some("x-default"));
        (!entries.is_empty()).then(|| entries.swap_remove(at.unwrap_or(0)).1)
    };
    Some(Notes {
        rating: plain(XMP, "Rating")
            .and_then(|stars| stars.parse::<f32>().ok())
            .map(|stars| stars.round().clamp(-1.0, 5.0) as i8),
        label: plain(XMP, "Label"),
        title: usual(DC, "title"),
        description: usual(DC, "description"),
        keywords: (entries(DC, "subject").into_iter())
            .map(|(_, text)| text)
            .collect(),
    })
}

/// The people the packet `text` says are in its photo, each once,
/// whatever the case of the name. None when it is no XML.
pub fn people(text: &str) -> Vec<String> {
    let Ok(doc) = roxmltree::Document::parse(text) else {
        return Vec::new();
    };
    let mut found: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        let name = name.trim();
        if !name.is_empty()
            && !found
                .iter()
                .any(|has| has.to_lowercase() == name.to_lowercase())
        {
            found.push(name.to_owned());
        }
    };
    if let Some(node) = element(&doc, IPTC_EXT, "PersonInImage") {
        for entry in node.descendants().filter(|e| e.has_tag_name((RDF, "li"))) {
            add(entry.text().unwrap_or_default());
        }
    }
    // A note of a region: its attribute, or an element in it.
    let said = |node: &roxmltree::Node, ns: &str, name: &str| -> Option<String> {
        (node.attribute((ns, name)).map(str::to_owned)).or_else(|| {
            (node.children())
                .find(|child| child.has_tag_name((ns, name)))
                .and_then(|child| child.text().map(str::to_owned))
        })
    };
    for node in doc.descendants() {
        if let Some(name) = said(&node, REGIONS, "Name") {
            let kind = said(&node, REGIONS, "Type").unwrap_or_default();
            if kind.trim().is_empty() || kind.trim().eq_ignore_ascii_case("face") {
                add(&name);
            }
        }
        if let Some(name) = said(&node, MS_REGION, "PersonDisplayName") {
            add(&name);
        }
    }
    found
}

/// The packet `text` with the note `field` in it, and every other byte
/// as it was. An error says why the packet cannot be written into.
pub fn set(text: &str, field: &Field) -> Result<String, String> {
    let doc = roxmltree::Document::parse(text)
        .map_err(|e| format!("it is no XMP that can be read ({e})"))?;
    let first = (descriptions(&doc).next()).ok_or("it has no description to write a note into")?;
    let (ns, name, shape) = field.lies();
    // What is put where: the bytes of a stretch of the text are
    // replaced, and a stretch without bytes is where something new goes.
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    // The name of an element as the text has it, with its prefix.
    let written = |node: &roxmltree::Node| -> String {
        let from = node.range().start + 1;
        let len = text[from..]
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .unwrap_or(0);
        text[from..from + len].to_owned()
    };
    // The prefix the packet has for a namespace where `node` is, or
    // the usual one with the words that say what it stands for.
    let prefix = |node: &roxmltree::Node, ns: &str| -> (String, String) {
        match node.lookup_prefix(ns).filter(|prefix| !prefix.is_empty()) {
            Some(prefix) => (prefix.to_owned(), String::new()),
            None => {
                let usual = match ns {
                    XMP => "xmp",
                    DC => "dc",
                    _ => "rdf",
                };
                // Another namespace may have the usual prefix here.
                let mut prefix = usual.to_owned();
                while node.lookup_namespace_uri(Some(&prefix)).is_some() {
                    prefix.push('_');
                }
                let says = format!(" xmlns:{prefix}=\"{ns}\"");
                (prefix, says)
            }
        }
    };
    // The note as an element named `named`, where `node` is.
    let as_element = |node: &roxmltree::Node, named: &str, says: &str, shape: &Shape| -> String {
        let (rdf, rdf_says) = prefix(node, RDF);
        let inner = match shape {
            Shape::Plain(value) => escaped(value),
            Shape::Alt(value) => format!(
                "<{rdf}:Alt{rdf_says}><{rdf}:li xml:lang=\"x-default\">{}</{rdf}:li></{rdf}:Alt>",
                escaped(value)
            ),
            Shape::Bag(values) => {
                let entries: String = (values.iter())
                    .map(|value| format!("<{rdf}:li>{}</{rdf}:li>", escaped(value)))
                    .collect();
                format!("<{rdf}:Bag{rdf_says}>{entries}</{rdf}:Bag>")
            }
        };
        format!("<{named}{says}>{inner}</{named}>")
    };
    // Where the note is now: more than one description may have it.
    let mut found = false;
    for description in descriptions(&doc) {
        if let Some(attribute) = (description.attributes())
            .find(|attribute| attribute.namespace() == Some(ns) && attribute.name() == name)
        {
            found = true;
            match &shape {
                Some(Shape::Plain(value)) => {
                    edits.push((attribute.range_value(), escaped(value)));
                }
                // A list cannot be an attribute, and a note that goes
                // takes its attribute along, with the space before it.
                _ => {
                    let range = attribute.range();
                    let from = text[..range.start].trim_end().len();
                    edits.push((from..range.end, String::new()));
                    if let Some(shape) = &shape {
                        let named = format!("{}:{name}", prefix(&description, ns).0);
                        let child = as_element(&description, &named, "", shape);
                        edits.push(inside(text, &description, &written(&description), child));
                    }
                }
            }
        }
        for node in (description.children()).filter(|node| node.has_tag_name((ns, name))) {
            found = true;
            let with = match &shape {
                Some(shape) => as_element(&node, &written(&node), &declared(text, &node), shape),
                None => String::new(),
            };
            edits.push((node.range(), with));
        }
    }
    if let (false, Some(shape)) = (found, &shape) {
        let (prefix, says) = prefix(&first, ns);
        match shape {
            // A text is an attribute of the first description, after
            // the name of its tag.
            Shape::Plain(value) => {
                let at = first.range().start + 1 + written(&first).len();
                let attribute = format!("{says} {prefix}:{name}=\"{}\"", escaped(value));
                edits.push((at..at, attribute));
            }
            _ => {
                let child = as_element(&first, &format!("{prefix}:{name}"), &says, shape);
                edits.push(inside(text, &first, &written(&first), child));
            }
        }
    }
    // From the end, so that the places before stay where they are.
    edits.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    let mut out = text.to_owned();
    for (range, with) in edits {
        out.replace_range(range, &with);
    }
    Ok(out)
}

/// What the start tag of `node` says its prefixes stand for, to say it
/// again in the tag that takes its place.
fn declared(text: &str, node: &roxmltree::Node) -> String {
    let tag = &text[node.range()];
    let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
    let mut says = String::new();
    let mut rest = tag;
    while let Some(at) = rest.find("xmlns") {
        rest = &rest[at..];
        let Some(quote) = rest.find(['"', '\'']) else {
            break;
        };
        let mark = rest[quote..].chars().next().unwrap_or('"');
        let Some(end) = rest[quote + 1..].find(mark) else {
            break;
        };
        says.push(' ');
        says.push_str(&rest[..quote + end + 2]);
        rest = &rest[quote + end + 2..];
    }
    says
}

/// Where a new element goes in the description `node`, whose tag is
/// named `named` in the text, and what goes there: before its end tag,
/// or in place of the `/>` of one that holds nothing yet.
fn inside(
    text: &str,
    node: &roxmltree::Node,
    named: &str,
    child: String,
) -> (Range<usize>, String) {
    let range = node.range();
    let whole = &text[range.clone()];
    match whole.ends_with("/>") && !whole[..whole.len() - 2].contains('>') {
        true => (range.end - 2..range.end, format!(">{child}</{named}>")),
        false => {
            let end = whole.rfind("</").unwrap_or(whole.len());
            (range.start + end..range.start + end, child)
        }
    }
}

/// A text as it stands in XML, in an attribute or between tags.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_people_in_a_photo_are_read_however_they_are_written() {
        let packet = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:Iptc4xmpExt="http://iptc.org/std/Iptc4xmpExt/2008-02-29/"
    xmlns:mwg-rs="http://www.metadataworkinggroup.com/schemas/regions/"
    xmlns:MP="http://ns.microsoft.com/photo/1.2/"
    xmlns:MPRI="http://ns.microsoft.com/photo/1.2/t/RegionInfo#"
    xmlns:MPReg="http://ns.microsoft.com/photo/1.2/t/Region#">
   <Iptc4xmpExt:PersonInImage><rdf:Bag>
    <rdf:li>Anna Kowalska</rdf:li><rdf:li> </rdf:li>
   </rdf:Bag></Iptc4xmpExt:PersonInImage>
   <mwg-rs:Regions rdf:parseType="Resource"><mwg-rs:RegionList><rdf:Bag>
    <rdf:li><rdf:Description mwg-rs:Name="anna kowalska" mwg-rs:Type="Face"/></rdf:li>
    <rdf:li><rdf:Description mwg-rs:Name="Tomek" mwg-rs:Type="Face"/></rdf:li>
    <rdf:li rdf:parseType="Resource"><mwg-rs:Name>Ola</mwg-rs:Name><mwg-rs:Type>Face</mwg-rs:Type></rdf:li>
    <rdf:li><rdf:Description mwg-rs:Name="Burek" mwg-rs:Type="Pet"/></rdf:li>
   </rdf:Bag></mwg-rs:RegionList></mwg-rs:Regions>
   <MP:RegionInfo rdf:parseType="Resource"><MPRI:Regions><rdf:Bag>
    <rdf:li MPReg:PersonDisplayName="Ewa" MPReg:Rectangle="0.1, 0.1, 0.2, 0.2"/>
   </rdf:Bag></MPRI:Regions></MP:RegionInfo>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#;
        assert_eq!(people(packet), ["Anna Kowalska", "Tomek", "Ola", "Ewa"]);
        assert!(people("no packet").is_empty());
    }

    /// A packet as Lightroom writes one beside a raw file, in short.
    const ADOBE: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
   xmp:Rating="3"
   xmp:Label="Green"
   crs:Exposure2012="+0.35">
   <dc:title>
    <rdf:Alt>
     <rdf:li xml:lang="de">Am Strand</rdf:li>
     <rdf:li xml:lang="x-default">On the beach</rdf:li>
    </rdf:Alt>
   </dc:title>
   <dc:subject>
    <rdf:Bag>
     <rdf:li>holiday</rdf:li>
     <rdf:li>Anna &amp; Ben</rdf:li>
    </rdf:Bag>
   </dc:subject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    /// One as darktable writes its own, with the stars as an element
    /// and its steps beside them.
    const DARKTABLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="XMP Core 4.4.0-Exiv2">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:darktable="http://darktable.sf.net/"
    darktable:history_end="3">
   <xmp:Rating xmlns:xmp="http://ns.adobe.com/xap/1.0/">1</xmp:Rating>
   <darktable:history><rdf:Seq><rdf:li darktable:operation="exposure"/></rdf:Seq></darktable:history>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    #[test]
    fn the_notes_of_a_packet_are_read() {
        let notes = read(ADOBE).unwrap();
        assert_eq!(notes.rating, Some(3));
        assert_eq!(notes.label.as_deref(), Some("Green"));
        assert_eq!(notes.title.as_deref(), Some("On the beach"));
        assert_eq!(notes.description, None);
        assert_eq!(notes.keywords, ["holiday", "Anna & Ben"]);
        assert_eq!(read(DARKTABLE).unwrap().rating, Some(1));
        // A packet that says nothing, and what is none.
        assert_eq!(read(&empty()), Some(Notes::default()));
        assert_eq!(read("not XML"), None);
        assert_eq!(read("<a/>"), None);
    }

    #[test]
    fn a_note_is_changed_where_it_is_and_nothing_else() {
        let rated = set(ADOBE, &Field::Rating(5)).unwrap();
        assert_eq!(rated, ADOBE.replace("xmp:Rating=\"3\"", "xmp:Rating=\"5\""));
        let rejected = set(DARKTABLE, &Field::Rating(-1)).unwrap();
        assert_eq!(
            rejected,
            DARKTABLE.replace(">1</xmp:Rating>", ">-1</xmp:Rating>")
        );
        assert_eq!(read(&rejected).unwrap().rating, Some(-1));
        // The same note again changes nothing at all.
        assert_eq!(set(ADOBE, &Field::Rating(3)).unwrap(), ADOBE);
        assert_eq!(set(DARKTABLE, &Field::Rating(1)).unwrap(), DARKTABLE);
        // More stars than there are, are five.
        assert_eq!(
            read(&set(ADOBE, &Field::Rating(9)).unwrap())
                .unwrap()
                .rating,
            Some(5)
        );
    }

    #[test]
    fn a_note_that_was_not_there_is_added() {
        // A label in a packet of darktable, which has no prefix for
        // it: the attribute says what its prefix stands for.
        let labelled = set(DARKTABLE, &Field::Label("Red".into())).unwrap();
        assert!(labelled.contains(
            "<rdf:Description xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmp:Label=\"Red\" rdf:about"
        ));
        let notes = read(&labelled).unwrap();
        assert_eq!(
            (notes.rating, notes.label.as_deref()),
            (Some(1), Some("Red"))
        );
        assert!(labelled.contains("darktable:operation=\"exposure\""));
        // A title and keywords, as elements before the end tag.
        let titled = set(DARKTABLE, &Field::Title("Anna <3".into())).unwrap();
        let tagged = set(
            &titled,
            &Field::Keywords(vec!["sea".into(), " ".into(), "sun".into()]),
        );
        let notes = read(&tagged.unwrap()).unwrap();
        assert_eq!(notes.title.as_deref(), Some("Anna <3"));
        assert_eq!(notes.keywords, ["sea", "sun"]);
        // Into a packet whose description holds nothing yet.
        let mut packet = empty();
        for field in [
            Field::Rating(4),
            Field::Description("Low sun, \"golden\" hour".into()),
            Field::Keywords(vec!["sea".into()]),
            Field::Title("Dunes".into()),
            Field::Label("Blue".into()),
        ] {
            packet = set(&packet, &field).unwrap();
        }
        let notes = read(&packet).unwrap();
        assert_eq!(notes.rating, Some(4));
        assert_eq!(notes.label.as_deref(), Some("Blue"));
        assert_eq!(notes.title.as_deref(), Some("Dunes"));
        assert_eq!(
            notes.description.as_deref(),
            Some("Low sun, \"golden\" hour")
        );
        assert_eq!(notes.keywords, ["sea"]);
        assert!(packet.contains("<?xpacket end=\"w\"?>"));
    }

    #[test]
    fn a_note_that_is_emptied_goes() {
        let untitled = set(ADOBE, &Field::Title(" ".into())).unwrap();
        assert!(!untitled.contains("dc:title"));
        let bare = set(&untitled, &Field::Keywords(Vec::new())).unwrap();
        let unlabelled = set(&bare, &Field::Label(String::new())).unwrap();
        assert!(!unlabelled.contains("xmp:Label"));
        let notes = read(&unlabelled).unwrap();
        assert_eq!(
            notes,
            Notes {
                rating: Some(3),
                ..Notes::default()
            }
        );
        assert!(unlabelled.contains("crs:Exposure2012=\"+0.35\""));
        // What is not there does not go twice.
        assert_eq!(
            set(&unlabelled, &Field::Label(String::new())).unwrap(),
            unlabelled
        );
        assert_eq!(
            set(&empty(), &Field::Title(String::new())).unwrap(),
            empty()
        );
    }

    #[test]
    fn a_list_is_written_in_place_of_the_list_that_was_there() {
        let retitled = set(ADOBE, &Field::Title("Beach".into())).unwrap();
        assert_eq!(read(&retitled).unwrap().title.as_deref(), Some("Beach"));
        assert!(!retitled.contains("Am Strand"));
        let tagged = set(ADOBE, &Field::Keywords(vec!["a&b".into()])).unwrap();
        assert_eq!(read(&tagged).unwrap().keywords, ["a&b"]);
        assert_eq!(
            read(&tagged).unwrap().title.as_deref(),
            Some("On the beach")
        );
        // An element that says its own prefix keeps saying it.
        let rated = set(DARKTABLE, &Field::Rating(2)).unwrap();
        assert!(rated.contains("<xmp:Rating xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">2</"));
    }

    #[test]
    fn what_is_no_packet_is_not_written_into() {
        assert!(set("not XML", &Field::Rating(1)).is_err());
        assert!(set("<a/>", &Field::Rating(1)).is_err());
    }

    #[test]
    fn notes_take_a_field_and_are_held_against_each_other() {
        let notes = read(ADOBE).unwrap();
        let more = notes.clone().with(&Field::Rating(7));
        assert_eq!(more.rating, Some(5));
        assert!(!more.same(&notes));
        let same = (notes.fields().iter()).fold(Notes::default(), |notes, field| notes.with(field));
        assert!(same.same(&notes));
        let none = Notes::default().with(&Field::Label(" ".into()));
        assert!(none.same(&Notes {
            rating: Some(0),
            ..Notes::default()
        }));
        let titled = Notes::default()
            .with(&Field::Title("a".into()))
            .with(&Field::Description("b".into()))
            .with(&Field::Keywords(vec!["c".into(), String::new()]));
        assert_eq!(titled.keywords, ["c"]);
        assert_eq!(
            (titled.title.as_deref(), titled.description.as_deref()),
            (Some("a"), Some("b"))
        );
    }
}
