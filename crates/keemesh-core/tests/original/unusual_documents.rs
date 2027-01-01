//! The documents for `unusual.rs`: values in every form that somebody could
//! write, elements that are missing, empty, repeated or in another order.

use crate::unusual::File;

/// Identifiers of the objects in the documents.
const TOP: &str = "dG9wLWdyb3VwLS0tLS0tMQ==";
const INNER: &str = "aW5uZXItZ3JvdXAtLS0tMQ==";
const ENTRY: &str = "ZW50cnktLS0tLS0tLS0tMQ==";
const OTHER: &str = "b3RoZXItb2JqZWN0LS0tMQ==";

const TIMES: &str = "<Times><CreationTime>AAAAAAAAAAA=</CreationTime>\
    <LastModificationTime>gDzM1w4AAAA=</LastModificationTime>\
    <LastAccessTime>gDzM1w4AAAA=</LastAccessTime><ExpiryTime>gDzM1w4AAAA=</ExpiryTime>\
    <Expires>True</Expires><UsageCount>7</UsageCount>\
    <LocationChanged>gDzM1w4AAAA=</LocationChanged></Times>";

/// A document with these parts in the settings, the topmost group and the
/// entry. Behind them stand two passwords. They are wrong if anything that is
/// protected before them was not decrypted.
fn parts(meta: &str, group: &str, entry: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\
         <KeePassFile><Meta><DatabaseName>Example</DatabaseName>{meta}</Meta><Root>\
         <Group><UUID>{TOP}</UUID><Name>Top</Name>{group}\
         <Entry><UUID>{ENTRY}</UUID>{entry}\
         <String><Key>Password</Key><Value Protected=\"True\">[[first secret]]</Value></String>\
         </Entry><Entry><UUID>{OTHER}</UUID>{TIMES}\
         <String><Key>Password</Key><Value Protected=\"True\">[[second secret]]</Value></String>\
         </Entry></Group></Root></KeePassFile>"
    )
}

/// The same with this in one of the three places.
fn at(place: &str, content: &str) -> String {
    match place {
        "Meta" => parts(content, "", ""),
        "Group" => parts("", content, ""),
        "Entry" => parts("", "", content),
        "Root" => usual().replace("</Root>", &format!("{content}</Root>")),
        _ => panic!("{place}"),
    }
}

/// A document with nothing unusual.
pub(crate) fn usual() -> String {
    parts(
        "<CustomData><Item><Key>k</Key><Value>v</Value></Item></CustomData>",
        "<Notes>a note</Notes>",
        &format!(
            "{TIMES}<String><Key>Title</Key><Value>Title</Value></String>\
             <Binary><Key>file</Key><Value Ref=\"1\"/></Binary>"
        ),
    )
}

pub(crate) fn documents() -> Vec<File> {
    let all = [
        around(),
        values(),
        fields_and_attachments(),
        objects(),
        empty(),
        repeated(),
    ];
    let all = all.into_iter().flatten();
    all.map(|(name, document)| File::new(&name, document))
        .collect()
}

/// Names and documents.
type Named = Vec<(String, String)>;

fn named<const N: usize>(all: [(&str, String); N]) -> Named {
    all.map(|(name, document)| (name.into(), document)).into()
}

/// The text around the elements.
fn around() -> Named {
    let usual = usual();
    let (declaration, bare) = usual.split_once("?>").unwrap();
    let (front, rest) = usual.split_once("<Meta>").unwrap();
    let (meta, rest) = rest.split_once("</Meta>").unwrap();
    let (root, end) = rest.split_once("</KeePassFile>").unwrap();
    named([
        ("no declaration", bare.into()),
        ("a mark of the encoding", format!("\u{FEFF}{usual}")),
        ("white space everywhere", usual.replace("><", ">\r\n\t<")),
        ("another encoding in the declaration", {
            let declaration = declaration.replace("utf-8", "iso-8859-1");
            format!("{declaration}?>{}", bare.replace("a note", "ä€"))
        }),
        (
            "comments",
            usual.replace("<Entry>", "<!-- a --><Entry><!-- b -->"),
        ),
        ("instructions", usual.replace("<Entry>", "<?a b?><Entry>")),
        (
            "a namespace",
            usual.replace("<KeePassFile>", "<KeePassFile xmlns:x=\"y\">"),
        ),
        (
            "the root before the settings",
            format!("{front}{root}<Meta>{meta}</Meta></KeePassFile>{end}"),
        ),
        ("no settings", format!("{front}{rest}")),
        ("two settings", {
            let second = "<Meta><DefaultUserName>a</DefaultUserName></Meta>";
            format!("{front}<Meta>{meta}</Meta>{second}{rest}")
        }),
        (
            "two roots",
            usual.replace("</KeePassFile>", "<Root></Root></KeePassFile>"),
        ),
        (
            "two groups at the top",
            at("Root", &format!("<Group><UUID>{INNER}</UUID></Group>")),
        ),
        (
            "no group",
            "<KeePassFile><Meta></Meta><Root></Root></KeePassFile>".into(),
        ),
        ("unknown attributes", {
            let marked = usual.replace("<Entry>", "<Entry New=\"1\">");
            marked.replace("<Key>", "<Key a=\"b\">")
        }),
        (
            "an element in another case",
            usual
                .replace("<Notes>", "<notes>")
                .replace("</Notes>", "</notes>"),
        ),
    ])
}

/// Each kind of value in other forms than the usual one.
fn values() -> Named {
    let mut all = Named::new();
    let mut add = |place: &str, name: &str, text: &str| {
        let element = format!("<{name}>{text}</{name}>");
        all.push((format!("{name} {text:?}"), at(place, &element)));
    };
    for text in ["true", "FALSE", " False ", "1", "", "no"] {
        add("Meta", "RecycleBinEnabled", text);
        add("Group", "EnableAutoType", text);
        add("Entry", "QualityCheck", text);
    }
    for text in [
        "+5",
        " 5 ",
        "05",
        "-1",
        "-2",
        "5.0",
        "",
        "2147483648",
        "4294967296",
        "99999999999999999999",
    ] {
        add("Meta", "HistoryMaxItems", text);
        add("Meta", "HistoryMaxSize", text);
        add("Meta", "MaintenanceHistoryDays", text);
        add("Entry", "IconID", text);
    }
    for text in ["#ff0000", "red", "#FFF", "#GGGGGG", "FF0000", " #FF0000 "] {
        add("Entry", "ForegroundColor", text);
    }
    for text in ["", "AAAA", " aW5uZXItZ3JvdXAtLS0tMQ== ", "no uuid"] {
        add("Meta", "RecycleBinUUID", text);
    }
    for text in ["a;b", "a, b ;; c", ";", "a;a", "a\tb"] {
        add("Entry", "Tags", text);
    }
    for text in ["2147483648", "-1", ""] {
        let times = TIMES.replace(">7<", &format!(">{text}<"));
        all.push((format!("UsageCount {text:?}"), at("Entry", &times)));
    }
    for text in [
        "2020-01-02T03:04:05Z",
        "2020-01-02T03:04:05+02:00",
        "2020-01-02",
        "AAAA",
        "",
        " gDzM1w4AAAA= ",
        "gDzM1w4AAAA",
        "//////////8=",
        "/3839HUAAAA=",
    ] {
        let times = TIMES.replace("gDzM1w4AAAA=", text);
        all.push((format!("time {text:?}"), at("Entry", &times)));
    }
    for text in ["", "AAAA", "AAAAAAAAAAAAAAAAAAAAAA==", "no uuid"] {
        let document = usual().replace(OTHER, text);
        all.push((format!("UUID of an entry {text:?}"), document));
    }
    for text in [
        "<![CDATA[a<b]]>",
        "a<!-- b -->c",
        "&#x41;&#66;",
        "&#xD;",
        "a\r\nb",
        " ",
        "&#32;",
        "&#xFEFF;a",
        "a<?b c?>d",
        "]]&gt;",
        "\u{85}\u{2028}",
    ] {
        let note = format!("<Notes>{text}</Notes>");
        all.push((format!("text {text:?}"), at("Group", &note)));
        let field = field("Own", &format!("<Value>{text}</Value>"));
        all.push((format!("field {text:?}"), at("Entry", &field)));
    }
    all
}

fn field(key: &str, value: &str) -> String {
    format!("<String><Key>{key}</Key>{value}</String>")
}

fn fields_and_attachments() -> Named {
    let protected = |mark: &str, value: &str| {
        let value = format!("<Value Protected=\"{mark}\">{value}</Value>");
        at("Entry", &field("Own", &value))
    };
    let binary = |value: &str| at("Entry", &format!("<Binary><Key>file</Key>{value}</Binary>"));
    let list = |number: u8| {
        let list = format!("<Binaries><Binary ID=\"{number}\">b2xk</Binary></Binaries>");
        let file = format!("<Binary><Key>file</Key><Value Ref=\"{number}\"/></Binary>");
        parts(&list, "", &file)
    };
    named([
        ("Protected true", protected("true", "[[own]]")),
        ("Protected 1", protected("1", "[[own]]")),
        ("Protected False", protected("False", "own")),
        ("Protected false", protected("false", "own")),
        ("a protected value that is empty", protected("True", "")),
        (
            "a protected value with white space",
            protected("True", "\r\n [[own secret]] \r\n"),
        ),
        (
            "protected texts outside of the fields",
            parts(
                "<DatabaseDescription Protected=\"True\">[[a]]</DatabaseDescription>",
                "<Notes Protected=\"True\">[[b]]</Notes>",
                "<OverrideURL Protected=\"True\">[[c]]</OverrideURL>\
                 <Tags Protected=\"True\">[[d]]</Tags>",
            ),
        ),
        ("a field without a value", at("Entry", &field("Own", ""))),
        (
            "a field without a name",
            at("Entry", "<String><Value>a</Value></String>"),
        ),
        (
            "a field with an empty name",
            at("Entry", &field("", "<Value>a</Value>")),
        ),
        (
            "the value before the name",
            at("Entry", "<String><Value>a</Value><Key>Own</Key></String>"),
        ),
        (
            "two values",
            at("Entry", &field("Own", "<Value>a</Value><Value>b</Value>")),
        ),
        ("a number without a content", binary("<Value Ref=\"7\"/>")),
        ("a number that is none", binary("<Value Ref=\"x\"/>")),
        ("a number with a zero", binary("<Value Ref=\"01\"/>")),
        ("a content in the entry", binary("<Value>Zmlyc3Q=</Value>")),
        (
            "a protected content in the entry",
            binary("<Value Protected=\"True\">[[inside]]</Value>"),
        ),
        (
            "a compressed content in the entry",
            // The checksum at its end is wrong.
            binary("<Value Compressed=\"True\">H4sIAAAAAAAA/0vLLCouAQBDQ6d5BQAAAA==</Value>"),
        ),
        ("an empty content", binary("<Value/>")),
        ("no value of an attachment", binary("")),
        ("a list of contents in the settings", list(5)),
        ("a list with a number that is there", list(0)),
    ])
}

/// Groups, entries, versions, icons and records of deleted objects.
fn objects() -> Named {
    let usual = usual();
    let version = |uuid: &str, more: &str| {
        format!("<History><Entry><UUID>{uuid}</UUID>{more}</Entry></History>")
    };
    let icon = |content: &str| at("Meta", &format!("<CustomIcons>{content}</CustomIcons>"));
    let deleted = |content: &str| {
        let object = format!("<DeletedObject>{content}</DeletedObject>");
        at(
            "Root",
            &format!("<DeletedObjects>{object}</DeletedObjects>"),
        )
    };
    let time = "<DeletionTime>gDzM1w4AAAA=</DeletionTime>";
    let without = |uuid: &str| usual.replace(&format!("<UUID>{uuid}</UUID>"), "");
    named([
        ("no UUID of an entry", without(OTHER)),
        ("no UUID of the top", without(TOP)),
        ("two entries with one UUID", usual.replace(OTHER, ENTRY)),
        ("no times", usual.replace(TIMES, "")),
        (
            "a deleted object that is there",
            deleted(&format!("<UUID>{ENTRY}</UUID>{time}")),
        ),
        (
            "a deleted object without a time",
            deleted(&format!("<UUID>{INNER}</UUID>")),
        ),
        ("a deleted object without a UUID", deleted(time)),
        (
            "a deleted object with an empty time",
            deleted(&format!("<UUID>{INNER}</UUID><DeletionTime/>")),
        ),
        (
            "an earlier version with another UUID",
            at("Entry", &version(INNER, "")),
        ),
        (
            "an earlier version without a UUID",
            at("Entry", "<History><Entry><Tags>a</Tags></Entry></History>"),
        ),
        (
            "a history in a history",
            at("Entry", &version(ENTRY, &version(ENTRY, "<Tags>a</Tags>"))),
        ),
        (
            "the history before the times",
            at("Entry", &(version(ENTRY, TIMES) + TIMES)),
        ),
        (
            "an icon without data",
            icon(&format!("<Icon><UUID>{INNER}</UUID></Icon>")),
        ),
        (
            "an icon without a UUID",
            icon("<Icon><Data>AAAA</Data></Icon>"),
        ),
        (
            "an icon that is there twice",
            icon(&format!(
                "<Icon><UUID>{INNER}</UUID><Data>AAAA</Data></Icon>\
                 <Icon><UUID>{INNER}</UUID><Data>AAAB</Data></Icon>"
            )),
        ),
        (
            "the hash of a header",
            at(
                "Meta",
                "<HeaderHash>AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=</HeaderHash>",
            ),
        ),
        (
            "the order from behind",
            at(
                "Entry",
                &format!(
                    "<CustomData/><AutoType/><Binary><Key>file</Key><Value Ref=\"0\"/></Binary>{}\
                     <OverrideURL>u</OverrideURL>{TIMES}<IconID>3</IconID>",
                    field("Title", "<Value>t</Value>")
                ),
            ),
        ),
    ])
}

/// Elements without content in both ways to write them, and parts that lack
/// something.
fn empty() -> Named {
    let mut all = Named::new();
    for (place, names) in [
        (
            "Meta",
            &["MemoryProtection", "CustomIcons", "Binaries", "CustomData"][..],
        ),
        ("Group", &["Times", "CustomData", "Entry", "Group"]),
        (
            "Entry",
            &[
                "Times",
                "String",
                "Binary",
                "AutoType",
                "CustomData",
                "History",
            ],
        ),
        ("Root", &["DeletedObjects"]),
    ] {
        for name in names {
            for form in [format!("<{name}/>"), format!("<{name}></{name}>")] {
                all.push((format!("{form} in {place}"), at(place, &form)));
            }
        }
    }
    for (place, outer, inner) in [
        ("Meta", "CustomIcons", "Icon"),
        ("Meta", "CustomData", "Item"),
        ("Group", "CustomData", "Item"),
        ("Entry", "CustomData", "Item"),
        ("Entry", "AutoType", "Association"),
        ("Entry", "History", "Entry"),
    ] {
        for form in [format!("<{inner}/>"), format!("<{inner}></{inner}>")] {
            let form = format!("<{outer}>{form}</{outer}>");
            all.push((format!("{form} in {place}"), at(place, &form)));
        }
    }
    let association = |part: &str| {
        let association = format!("<Association>{part}</Association>");
        at("Entry", &format!("<AutoType>{association}</AutoType>"))
    };
    all.extend(named([
        (
            "an association without a sequence",
            association("<Window>w</Window>"),
        ),
        (
            "an association without a window",
            association("<KeystrokeSequence>k</KeystrokeSequence>"),
        ),
    ]));
    for place in ["Meta", "Group", "Entry"] {
        for (what, part) in [("name", "<Value>v</Value>"), ("value", "<Key>k</Key>")] {
            let item = format!("<CustomData><Item>{part}</Item></CustomData>");
            let name = format!("an item without a {what} in {place}");
            all.push((name, at(place, &item)));
        }
    }
    all
}

/// Elements that should be there once.
fn repeated() -> Named {
    let item = |name: &str| {
        let item = format!("<Item><Key>{name}</Key><Value>{name}</Value></Item>");
        format!("<CustomData>{item}</CustomData>")
    };
    let version = |tag: &str| {
        let version = format!("<Entry><UUID>{ENTRY}</UUID><Tags>{tag}</Tags></Entry>");
        format!("<History>{version}</History>")
    };
    let mut all = Named::new();
    for (place, first, second) in [
        (
            "Meta",
            "<DatabaseDescription>a</DatabaseDescription>",
            "<DatabaseDescription>b</DatabaseDescription>",
        ),
        ("Meta", &item("a"), &item("b")),
        (
            "Meta",
            "<MemoryProtection><ProtectTitle>True</ProtectTitle></MemoryProtection>",
            "<MemoryProtection><ProtectNotes>True</ProtectNotes></MemoryProtection>",
        ),
        ("Group", "<Notes>a</Notes>", "<Notes>b</Notes>"),
        ("Group", &item("a"), &item("b")),
        ("Entry", "<OverrideURL>a</OverrideURL>", "<OverrideURL/>"),
        (
            "Entry",
            "<Times><UsageCount>1</UsageCount></Times>",
            "<Times><Expires>True</Expires></Times>",
        ),
        (
            "Entry",
            "<AutoType><DefaultSequence>a</DefaultSequence></AutoType>",
            "<AutoType><Enabled>False</Enabled></AutoType>",
        ),
        ("Entry", &version("a"), &version("b")),
        ("Entry", &item("a"), &item("a")),
        (
            "Entry",
            &field("Title", "<Value>a</Value>"),
            &field("Title", "<Value>b</Value>"),
        ),
        (
            "Entry",
            "<Binary><Key>file</Key><Value Ref=\"0\"/></Binary>",
            "<Binary><Key>file</Key><Value Ref=\"1\"/></Binary>",
        ),
    ] {
        let (name, _) = first[1..].split_once('>').unwrap();
        let document = at(place, &format!("{first}{second}"));
        all.push((format!("twice in {place}: {name}"), document));
    }
    all
}
