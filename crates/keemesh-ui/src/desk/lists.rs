//! The lists that the window shows. The program changes the rows; the window
//! has the same lists from the start to the end.

use slint::{ComponentHandle, SharedString};

use crate::{
    generated::{
        AttachmentRow, Browser, CalendarDay, CentralSetup, Choice, CodeRow, Compact, ComparedPart,
        CostRow, DatabaseRow, DatePicker, DetailField, Details, EditedField, EntryEditor, EntryRow,
        Generator, History, IconList, IconMenu, IconPicker, IconRemoval, IconRow, ImportNote,
        MainWindow, MenuEntry, NamedIcon, Notice, Preferences, ServerItem, Shell, StartPage,
        TabInfo, TargetGroup, TreeRow, Unlock, Unwatched, VersionRow,
    },
    rows::Rows,
};

/// The lists of the window.
pub(super) struct Lists {
    pub(super) tabs: Rows<TabInfo>,
    pub(super) notices: Rows<Notice>,
    pub(super) databases: Rows<DatabaseRow>,
    pub(super) costs: Rows<CostRow>,
    pub(super) unwatched: Rows<Unwatched>,
    pub(super) tree: Rows<TreeRow>,
    pub(super) entries: Rows<EntryRow>,
    pub(super) group_menu: Rows<MenuEntry>,
    pub(super) entry_menu: Rows<MenuEntry>,
    pub(super) main_menu: Rows<MenuEntry>,
    pub(super) compact_menu: Rows<MenuEntry>,
    pub(super) way_to_folder: Rows<SharedString>,
    pub(super) icon_menu: Rows<MenuEntry>,
    pub(super) fields: Rows<DetailField>,
    pub(super) tags: Rows<SharedString>,
    pub(super) attachments: Rows<AttachmentRow>,
    pub(super) codes: Rows<CodeRow>,
    pub(super) edited_fields: Rows<EditedField>,
    pub(super) edited_attachments: Rows<AttachmentRow>,
    pub(super) picked_icons: Rows<NamedIcon>,
    pub(super) built_in_icons: Rows<i32>,
    pub(super) picker_notes: Rows<ImportNote>,
    pub(super) replacements: Rows<NamedIcon>,
    pub(super) icon_databases: Rows<Choice>,
    pub(super) icon_rows: Rows<IconRow>,
    pub(super) icon_notes: Rows<ImportNote>,
    pub(super) versions: Rows<VersionRow>,
    pub(super) compared: Rows<ComparedPart>,
    pub(super) target_groups: Rows<TreeRow>,
    pub(super) server_way: Rows<SharedString>,
    pub(super) server_items: Rows<ServerItem>,
    pub(super) days: Rows<CalendarDay>,
    pub(super) character_groups: Rows<bool>,
}

impl Lists {
    pub(super) fn new(window: &MainWindow) -> Self {
        let lists = Self {
            tabs: Rows::new(),
            notices: Rows::new(),
            databases: Rows::new(),
            costs: Rows::new(),
            unwatched: Rows::new(),
            tree: Rows::new(),
            entries: Rows::new(),
            group_menu: Rows::new(),
            entry_menu: Rows::new(),
            main_menu: Rows::new(),
            compact_menu: Rows::new(),
            way_to_folder: Rows::new(),
            icon_menu: Rows::new(),
            fields: Rows::new(),
            tags: Rows::new(),
            attachments: Rows::new(),
            codes: Rows::new(),
            edited_fields: Rows::new(),
            edited_attachments: Rows::new(),
            picked_icons: Rows::new(),
            built_in_icons: Rows::new(),
            picker_notes: Rows::new(),
            replacements: Rows::new(),
            icon_databases: Rows::new(),
            icon_rows: Rows::new(),
            icon_notes: Rows::new(),
            versions: Rows::new(),
            compared: Rows::new(),
            target_groups: Rows::new(),
            server_way: Rows::new(),
            server_items: Rows::new(),
            days: Rows::new(),
            character_groups: Rows::new(),
        };
        let shell = window.global::<Shell>();
        shell.set_tabs(lists.tabs.model());
        shell.set_notices(lists.notices.model());
        window
            .global::<StartPage>()
            .set_databases(lists.databases.model());
        window.global::<Unlock>().set_costs(lists.costs.model());
        window
            .global::<Preferences>()
            .set_unwatched(lists.unwatched.model());
        let browser = window.global::<Browser>();
        browser.set_tree(lists.tree.model());
        browser.set_entries(lists.entries.model());
        browser.set_group_menu(lists.group_menu.model());
        browser.set_entry_menu(lists.entry_menu.model());
        browser.set_main_menu(lists.main_menu.model());
        window
            .global::<Compact>()
            .set_menu_entries(lists.compact_menu.model());
        window
            .global::<Compact>()
            .set_way(lists.way_to_folder.model());
        window
            .global::<IconMenu>()
            .set_entries(lists.icon_menu.model());
        let details = window.global::<Details>();
        details.set_fields(lists.fields.model());
        details.set_tags(lists.tags.model());
        details.set_attachments(lists.attachments.model());
        details.set_codes(lists.codes.model());
        let editor = window.global::<EntryEditor>();
        editor.set_fields(lists.edited_fields.model());
        editor.set_attachments(lists.edited_attachments.model());
        let picker = window.global::<IconPicker>();
        picker.set_own(lists.picked_icons.model());
        picker.set_built_in(lists.built_in_icons.model());
        picker.set_notes(lists.picker_notes.model());
        window
            .global::<IconRemoval>()
            .set_replacements(lists.replacements.model());
        let icons = window.global::<IconList>();
        icons.set_databases(lists.icon_databases.model());
        icons.set_rows(lists.icon_rows.model());
        icons.set_notes(lists.icon_notes.model());
        let history = window.global::<History>();
        history.set_versions(lists.versions.model());
        history.set_parts(lists.compared.model());
        window.global::<DatePicker>().set_days(lists.days.model());
        window
            .global::<TargetGroup>()
            .set_groups(lists.target_groups.model());
        let setup = window.global::<CentralSetup>();
        setup.set_way(lists.server_way.model());
        setup.set_items(lists.server_items.model());
        window
            .global::<Generator>()
            .set_groups(lists.character_groups.model());
        lists
    }
}
