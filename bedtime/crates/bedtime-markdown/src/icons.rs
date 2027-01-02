//! Monochrome, stepped silhouettes on the same two-unit grid as bEd's pixel pack.
bedtime_ui::define_icons! {
    prefix: "markdown",
    dir: "../assets/icons",
    pub PENCIL => "pencil",
    pub BOOK => "book",
    pub BOLD => "bold",
    pub ITALIC => "italic",
    pub STRIKE => "strike",
    pub INLINE => "inline-code",
    pub LINK => "link",
    pub HEADING => "heading",
    pub LIST => "list",
    pub TABLE => "table",
    pub MORE => "more",
}

#[test]
fn toolbar_icons_parse() {
    bedtime_ui::icons::validate_pack(PACK);
}
