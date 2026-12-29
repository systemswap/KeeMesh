use super::*;

fn address(text: &str) -> Address {
    Address::parse(text).unwrap()
}

#[test]
fn addresses_are_always_written_in_the_same_way() {
    for (text, expected) in [
        (
            "https://192.168.1.10:5006/Family/Drive/Private.kdbx",
            "https://192.168.1.10:5006/Family/Drive/Private.kdbx",
        ),
        (" HTTPS://NAS.Local/a.kdbx\n", "https://nas.local/a.kdbx"),
        ("https://nas.local./a.kdbx", "https://nas.local/a.kdbx"),
        ("https://nas:443/a.kdbx", "https://nas/a.kdbx"),
        ("https://nas:80/a.kdbx", "https://nas:80/a.kdbx"),
        ("http://nas:80/a.kdbx", "http://nas/a.kdbx"),
        ("http://nas:443/a.kdbx", "http://nas:443/a.kdbx"),
        ("https://my_nas-2/a.kdbx", "https://my_nas-2/a.kdbx"),
        (
            "https://[2001:DB8:0::1]:5006/a.kdbx",
            "https://[2001:db8::1]:5006/a.kdbx",
        ),
        ("https://nas//a///b.kdbx", "https://nas/a/b.kdbx"),
        (
            "https://nas/Müsli & Co/50% (a+b);=.kdbx",
            "https://nas/M%C3%BCsli%20%26%20Co/50%25%20%28a%2Bb%29%3B%3D.kdbx",
        ),
        (
            "https://nas/M%c3%bcsli%20%26%20Co/50%25.kdbx",
            "https://nas/M%C3%BCsli%20%26%20Co/50%25.kdbx",
        ),
        // Not text in UTF-8.
        ("https://nas/M%FCsli.kdbx", "https://nas/M%FCsli.kdbx"),
        ("https://nas/%3F%23.kdbx", "https://nas/%3F%23.kdbx"),
        ("https://nas/a%zz%2.kdbx", "https://nas/a%25zz%252.kdbx"),
    ] {
        let read = address(text);
        assert_eq!(read.url(Resource::Database).as_deref(), Some(expected));
        assert_eq!(address(expected), read);
    }
}

/// Whoever writes the scheme in capital letters must not be told that the
/// connection is encrypted, and nothing is encrypted then without being checked.
#[test]
fn the_scheme_in_any_spelling() {
    for (text, is_encrypted) in [
        ("http://nas/a.kdbx", false),
        ("HTTP://nas/a.kdbx", false),
        ("hTtP://nas/a.kdbx", false),
        ("https://nas/a.kdbx", true),
        ("HTTPS://nas/a.kdbx", true),
        ("HttpS://nas/a.kdbx", true),
    ] {
        assert_eq!(address(text).is_encrypted(), is_encrypted, "{text}");
        let server = text.strip_suffix("/a.kdbx").unwrap();
        let same = Address::of_file(server, "a.kdbx").unwrap();
        assert_eq!(same, address(text));
    }
}

#[test]
fn what_is_no_address_of_a_file() {
    for text in [
        "",
        "nas/a.kdbx",
        "//nas/a.kdbx",
        "ftp://nas/a.kdbx",
        "file:///a.kdbx",
        "https:/nas/a.kdbx",
        "https://",
        "https:///a.kdbx",
        "https://nas",
        "https://nas/",
        "https://nas/folder/",
        "https://nas/a.kdbx?x=1",
        "https://nas/a.kdbx#x",
        "https://nas?/a.kdbx",
        // The name and the password have their own place.
        "https://user:secret@nas/a.kdbx",
        "https://nas@other/a.kdbx",
        "https://nas:0/a.kdbx",
        "https://nas:/a.kdbx",
        "https://nas:+1/a.kdbx",
        "https://nas:65536/a.kdbx",
        "https://nas:x/a.kdbx",
        "https://[::1/a.kdbx",
        "https://[::1]x/a.kdbx",
        "https://[nas]/a.kdbx",
        "https://[fe80::1%25eth0]/a.kdbx",
        "https://::1/a.kdbx",
        "https://192.168.1/a.kdbx",
        "https://192.168.1.256/a.kdbx",
        "https://0x7f.1/a.kdbx",
        "https://n as/a.kdbx",
        "https://nas\r\nX: y/a.kdbx",
        "https://nas\\other/a.kdbx",
        "https://nas..local/a.kdbx",
        "https://.nas/a.kdbx",
        "https://müsli.example/a.kdbx",
        "https://nas/../a.kdbx",
        "https://nas/a/%2e%2E/b.kdbx",
        "https://nas/./a.kdbx",
        "https://nas/a%2Fb.kdbx",
        "https://nas/a%00.kdbx",
    ] {
        assert_eq!(Address::parse(text), None, "{text}");
    }
    let long = format!("https://{}/a.kdbx", "a".repeat(64));
    assert_eq!(Address::parse(&long), None);
    let long = format!("https://{}a/a.kdbx", "a.".repeat(127));
    assert_eq!(Address::parse(&long), None);
}

/// A path from the configuration or a list has no encoding.
#[test]
fn the_path_can_be_separate() {
    for (server, path, expected) in [
        ("https://nas:5006", "/folder/a.kdbx", "/folder/a.kdbx"),
        ("https://nas:5006/", "folder/a.kdbx", "/folder/a.kdbx"),
        (
            "https://nas/remote%20/dav",
            "/a.kdbx",
            "/remote%20/dav/a.kdbx",
        ),
        ("https://nas", "/50%20?#.kdbx", "/50%2520%3F%23.kdbx"),
    ] {
        let address = Address::of_file(server, path).unwrap();
        assert_eq!(address.path(Resource::Database).as_deref(), Some(expected));
    }
    for (server, path) in [
        ("https://nas", ""),
        ("https://nas", "/"),
        ("https://nas", "/folder/"),
        ("https://nas", "/../a.kdbx"),
        ("https://nas?x", "/a.kdbx"),
        ("nas", "/a.kdbx"),
    ] {
        assert_eq!(Address::of_file(server, path), None, "{server} {path}");
    }
}

#[test]
fn files_beside_the_database() {
    let address = address("https://nas/my folder/a.kdbx");
    let path = |resource| address.path(resource);
    assert_eq!(path(Resource::Folder).as_deref(), Some("/my%20folder/"));
    assert_eq!(
        path(Resource::Beside(".a.kdbx.keemesh-tmp-01")).as_deref(),
        Some("/my%20folder/.a.kdbx.keemesh-tmp-01")
    );
    // Each of these would be the folder or something outside of it. To delete
    // it would be a disaster.
    for name in ["", ".", "..", "/", "a/b", "../a", "a\0"] {
        assert_eq!(path(Resource::Beside(name)), None, "{name:?}");
        assert_eq!(address.url(Resource::Beside(name)), None, "{name:?}");
    }
}

#[test]
fn addresses_in_answers() {
    let inside = |name: &str| Location::Inside(name.as_bytes().to_vec());
    let address = address("https://nas:5006/my folder/b/a.kdbx");
    for (text, expected) in [
        // A whole path.
        ("/my%20folder/b/", Location::Folder),
        ("/my%20folder/b", Location::Folder),
        ("/my%20folder/b/a.kdbx", inside("a.kdbx")),
        ("\n /my%20folder/b/a.kdbx\t", inside("a.kdbx")),
        ("/my folder/b/a.kdbx", inside("a.kdbx")),
        ("/%6dy%20folder/%62/%61.kdbx", inside("a.kdbx")),
        ("//my%20folder//b//sub/", inside("sub")),
        ("/my%20folder/./b/a.kdbx", inside("a.kdbx")),
        // The address of the server in front, also another one.
        ("https://nas:5006/my%20folder/b/", Location::Folder),
        ("https://nas:5006/my%20folder/b/a.kdbx", inside("a.kdbx")),
        (
            "http://127.0.0.1:8080/my%20folder/b/a.kdbx",
            inside("a.kdbx"),
        ),
        ("HTTP://x/my%20folder/b/a.kdbx", inside("a.kdbx")),
        ("https://nas:5006", Location::Elsewhere),
        ("ftp://nas/my%20folder/b/a.kdbx", Location::Elsewhere),
        // Relative to the folder.
        ("a.kdbx", inside("a.kdbx")),
        ("./a.kdbx", inside("a.kdbx")),
        ("a:b.kdbx", inside("a:b.kdbx")),
        ("sub/", inside("sub")),
        ("sub/a.kdbx", Location::Elsewhere),
        ("./", Location::Folder),
        // Names that need care.
        ("/my%20folder/b/50%25.kdbx", inside("50%.kdbx")),
        ("/my%20folder/b/50%.kdbx", inside("50%.kdbx")),
        ("/my%20folder/b/a%2520b", inside("a%20b")),
        ("/my%20folder/b/%3F", inside("?")),
        // Not in the folder.
        ("", Location::Elsewhere),
        ("/", Location::Elsewhere),
        ("/my%20folder/", Location::Elsewhere),
        ("/my%20folder/bb/a.kdbx", Location::Elsewhere),
        ("/my%20folder/b/sub/a.kdbx", Location::Elsewhere),
        ("//x/my%20folder/b/a.kdbx", Location::Elsewhere),
        ("/My%20folder/b/a.kdbx", Location::Elsewhere),
        ("/my%20folder/b/../b/a.kdbx", Location::Elsewhere),
        ("/my%20folder/b/..", Location::Elsewhere),
        ("/my%20folder/b/%2e%2e", Location::Elsewhere),
        ("../b/a.kdbx", Location::Elsewhere),
        ("/my%20folder/b/x%2Fa.kdbx", Location::Elsewhere),
        ("/my%20folder%2Fb/a.kdbx", Location::Elsewhere),
        ("/my%20folder/b/a%00", Location::Elsewhere),
        ("/my%20folder/b/a.kdbx?x", Location::Elsewhere),
        ("/my%20folder/b/a.kdbx#x", Location::Elsewhere),
    ] {
        assert_eq!(address.locate(text), expected, "{text:?}");
    }
}

#[test]
fn the_folder_can_be_the_topmost_one() {
    let address = address("https://nas/a.kdbx");
    assert_eq!(address.path(Resource::Folder).as_deref(), Some("/"));
    for text in ["/", "https://nas/", "https://nas", "//", "./"] {
        assert_eq!(address.locate(text), Location::Folder, "{text}");
    }
    for text in ["/a.kdbx", "a.kdbx", "//a.kdbx"] {
        assert!(address.is_at(Resource::Database, text), "{text}");
    }
}

#[test]
fn an_answer_has_to_be_about_what_was_asked() {
    let address = address("https://nas/b/a.kdbx");
    assert!(address.is_at(Resource::Folder, "/b/"));
    assert!(address.is_at(Resource::Database, "/b/a.kdbx"));
    assert!(address.is_at(Resource::Beside("x"), "/b/x"));
    assert!(!address.is_at(Resource::Folder, "/b/a.kdbx"));
    assert!(!address.is_at(Resource::Database, "/b/"));
    assert!(!address.is_at(Resource::Database, "/b/A.kdbx"));
    assert!(!address.is_at(Resource::Beside("x"), "/b/a.kdbx"));
}

#[test]
fn debug_output_shows_no_address() {
    let text = format!("{:?}", address("https://nas/folder/a.kdbx"));
    assert_eq!(text, "Address { is_encrypted: true, .. }");
}

/// One form is for the configuration and has to be read again, the other one is for
/// the user.
#[test]
fn an_address_is_kept_and_shown() {
    for (server, path, url, shown) in [
        (
            "https://NAS:5006",
            "/Family/Our file.kdbx",
            "https://nas:5006/Family/Our%20file.kdbx",
            "https://nas:5006/Family/Our file.kdbx",
        ),
        (
            "http://[::1]:80/a%20b",
            "50%25 Übung?#.kdbx",
            "http://[::1]/a%20b/50%2525%20%C3%9Cbung%3F%23.kdbx",
            "http://[::1]/a b/50%25 Übung?#.kdbx",
        ),
    ] {
        let address = Address::of_file(server, path).unwrap();
        assert_eq!(address.to_url(), url);
        assert_eq!(address.shown(), shown);
        assert_eq!(Address::parse(&address.to_url()), Some(address));
    }
    let odd = Address::parse("https://nas/%FF%C3/a%25%3F.kdbx").unwrap();
    assert_eq!(odd.to_url(), "https://nas/%FF%C3/a%25%3F.kdbx");
    assert_eq!(Address::parse(&odd.to_url()), Some(odd));
}
