//! Finds one element of an XML document by its path from the root.

/// Follows the start and end tags of a document and tells when the reader is
/// inside the element at a given path.
///
/// It keeps two numbers and no list of open elements, so a document with any
/// depth of nesting costs no memory.
#[derive(Debug)]
pub(crate) struct XmlPath {
    path: &'static [&'static str],
    /// Number of open elements.
    depth: usize,
    /// How many of the open elements, counted from the root, are those of
    /// the path.
    matched: usize,
}

impl XmlPath {
    /// Looks for the element with this path. The first name is the one of
    /// the root element.
    pub(crate) fn new(path: &'static [&'static str]) -> Self {
        Self {
            path,
            depth: 0,
            matched: 0,
        }
    }

    /// Takes note of a start tag.
    pub(crate) fn enter(&mut self, name: &str) {
        if self.matched == self.depth && self.path.get(self.depth) == Some(&name) {
            self.matched = self.matched.saturating_add(1);
        }
        self.depth = self.depth.saturating_add(1);
    }

    /// Takes note of an end tag.
    pub(crate) fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
        self.matched = self.matched.min(self.depth);
    }

    /// Whether the element at the path is open and none inside it.
    pub(crate) fn is_here(&self) -> bool {
        self.matched == self.path.len() && self.depth == self.matched
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs through tags such as `a` and `/` and returns after which of them
    /// the path is reached.
    fn hits(path: &'static [&'static str], tags: &[&str]) -> Vec<usize> {
        let mut position = XmlPath::new(path);
        let mut hits = Vec::new();
        for (index, tag) in tags.iter().enumerate() {
            match *tag {
                "/" => position.leave(),
                name => position.enter(name),
            }
            if position.is_here() {
                hits.push(index);
            }
        }
        hits
    }

    #[test]
    fn finds_only_the_exact_path() {
        let path = &["a", "b", "c"];
        assert_eq!(hits(path, &["a", "b", "c", "/", "/", "/"]), [2]);
        assert_eq!(hits(path, &["a", "c", "/", "b", "c", "x", "/"]), [4, 6]);
        assert_eq!(hits(path, &["x", "a", "b", "c"]), [0; 0]);
        assert_eq!(hits(path, &["a", "x", "b", "c"]), [0; 0]);
        assert_eq!(hits(path, &["a", "b", "x", "c"]), [0; 0]);
        assert_eq!(hits(path, &["a", "a", "b", "c"]), [0; 0]);
        assert_eq!(hits(path, &["a", "b", "/", "b", "c"]), [4]);
        assert_eq!(hits(path, &["/", "/", "a", "b", "c"]), [4]);
    }
}
