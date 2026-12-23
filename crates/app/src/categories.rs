//! Add or edit a category (D-021): the user's own or a built-in one by file type (#93: name,
//! file types, folder), General's and Torrents' folder only. Opened from Options → Save to
//! (New, Edit...) and the Categories right-click menu (Add category, Properties); Delete
//! removes a category (General and Torrents stay), and Options → Save to restores the
//! built-in ones as shipped.

use std::path::Path;

use crate::dialogs::{Outcome, window};
use crate::model::{BuiltinEdit, Category, CustomCategory};
use crate::settings::Settings;
use crate::winui::{self, ButtonKind, LIGHT_BG, LIGHT_DISABLED, LIGHT_TEXT, r};

/// Run beside the window: make missing directories, preserving every existing file.
/// Attempt all categories even if one destination is unavailable. Only absolute folders are
/// made: a relative one would land wherever MDM happened to start (a download into such a
/// category makes its own folder when it saves).
pub fn initialize_folders(paths: &[std::path::PathBuf]) -> Result<(), String> {
    let mut errors = Vec::new();
    for path in paths.iter().filter(|p| p.is_absolute()) {
        if let Err(error) = std::fs::create_dir_all(path) {
            errors.push(crate::i18n::fmt(
                // i18n: a category folder couldn't be created; {folder} is its path, {error} is the system's explanation
                crate::i18n::t("Could not create {folder}: {error}"),
                &[
                    ("folder", &crate::i18n::isolate(&path.display().to_string())),
                    ("error", &crate::i18n::isolate(&error.to_string())),
                ],
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    New,
    /// A category of the user's or a built-in one (General and Torrents: only their folder).
    Edit(Category),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CategoryEdit {
    pub target: Target,
    pub name: String,
    pub types: String,
    /// The sites the category is limited to, as typed (`a.com *.a.com`); empty: every site.
    pub sites: String,
    /// The folder typed (empty: the default one).
    pub folder: String,
}

pub struct CategoryDialog {
    target: Target,
    name: String,
    types: String,
    sites: String,
    folder: String,
    /// Name has been given the focus (once, when the dialog opens).
    focused: bool,
    /// On a phone: the form it is, as a sheet over the page (phonekit's).
    phone_form: Option<crate::phonekit::Form>,
}

impl CategoryDialog {
    pub fn new() -> Self {
        CategoryDialog {
            target: Target::New,
            name: String::new(),
            types: String::new(),
            sites: String::new(),
            folder: String::new(),
            focused: false,
            phone_form: None,
        }
    }

    /// Edit `cat`, whose folder is `folder` now.
    pub fn edit(cat: Category, folder: &Path) -> Self {
        CategoryDialog {
            target: Target::Edit(cat),
            // A built-in category's name as the interface writes it (a name the user gave stays
            // as typed).
            name: cat.shown(),
            types: match cat {
                Category::Custom(id) => crate::model::custom(id)
                    .map(|c| c.types)
                    .unwrap_or_default(),
                c => c.types_text(),
            },
            sites: cat.sites().join(" "),
            folder: folder.display().to_string(),
            focused: false,
            phone_form: None,
        }
    }

    /// `names`: every category's name now (a new name must be another).
    pub fn show(&mut self, ctx: &egui::Context, names: &[String]) -> Outcome<CategoryEdit> {
        // General and Torrents: only the folder changes.
        let built_in = matches!(self.target, Target::Edit(c) if !c.editable());
        let title = match self.target {
            Target::New => crate::i18n::mark("Add category"),
            Target::Edit(_) => crate::i18n::mark("Category properties"),
        };
        let own = match self.target {
            Target::Edit(c) => c.shown(),
            Target::New => String::new(),
        };
        if crate::app::phone::active(ctx) {
            return self.phone(ctx, names, built_in, title, &own);
        }
        let out = window(
            ctx,
            "category-edit",
            title,
            [
                420.0,
                262.0 + crate::app::phone::phone_buttons_extra(ctx, 1),
            ],
            false,
            LIGHT_BG(),
            |ui, o| {
                let p = ui.painter().clone();
                let label = |y: f32, s: &str| {
                    winui::text_right(&p, o.x + 90.0, o.y + y, crate::i18n::t(s), LIGHT_TEXT())
                };
                label(26.0, crate::i18n::mark("Name:"));
                let name_box = winui::edit_light(
                    ui,
                    r(o, 98.0, 12.0, 310.0, 23.0),
                    &mut self.name,
                    !built_in,
                    false,
                );
                // Opened, the keys are in Name (a new category is named first).
                if !self.focused && !built_in {
                    name_box.request_focus();
                    self.focused = true;
                }
                label(57.0, crate::i18n::mark("File types:"));
                winui::edit_light(
                    ui,
                    r(o, 98.0, 43.0, 310.0, 23.0),
                    &mut self.types,
                    !built_in,
                    false,
                );
                winui::fit(
                    ui,
                    &p,
                    o.x + 98.0,
                    o.y + 80.0,
                    crate::i18n::t("Extensions separated by spaces, for example MP4 MKV R0*"),
                    LIGHT_DISABLED(),
                    o.x + 408.0,
                    "category-types-hint",
                );
                // The sites the category is limited to (#385): empty takes files from anywhere.
                // i18n: label in the category window: the web sites a category takes files from
                label(112.0, crate::i18n::mark("Sites:"));
                winui::edit_light(
                    ui,
                    r(o, 98.0, 98.0, 310.0, 23.0),
                    &mut self.sites,
                    !built_in,
                    false,
                );
                // Two lines: it says more than the file types' hint.
                winui::paragraph_until(
                    ui,
                    &p,
                    o.x + 98.0,
                    o.y + 135.0,
                    crate::i18n::t(
                        // i18n: hint under the category window's Sites box; keep a.com *.a.com as they are
                        "Addresses separated by spaces, for example a.com *.a.com; empty takes files from every site",
                    ),
                    LIGHT_DISABLED(),
                    o.x + 408.0,
                    o.y + 135.0 + 18.0,
                    13.0,
                );
                label(181.0, crate::i18n::mark("Folder:"));
                // Browse as wide as its label in this language (#192); the box ends 8 px before.
                let (browse_x, browse_w) =
                    winui::buttons_to_right(&p, 408.0, 8.0, &[("Browse...", 73.0)], 160.0)[0];
                winui::edit_light(
                    ui,
                    r(o, 98.0, 167.0, browse_x - 8.0 - 98.0, 23.0),
                    &mut self.folder,
                    true,
                    false,
                );
                if winui::button_light(
                    ui,
                    r(o, browse_x, 168.0, browse_w, 21.0),
                    "Browse...",
                    ButtonKind::Normal,
                    false,
                )
                .clicked()
                {
                    // i18n: title of the folder picker of the category dialog
                    let title = crate::i18n::t("Category folder").to_owned();
                    // From the folder typed, when there is one.
                    let typed = Path::new(self.folder.trim()).to_path_buf();
                    winui::start_pick(ui.ctx(), "category-folder", move || {
                        let mut pick = crate::winui::file_dialog(&title);
                        if typed.is_dir() {
                            pick = pick.set_directory(&typed);
                        }
                        pick.pick_folder()
                    });
                }
                if let Some(dir) = winui::picked(ui.ctx(), "category-folder") {
                    self.folder = dir.display().to_string();
                }
                let name = self.name.trim();
                // An empty name only greys OK; a name in use says so.
                // Compared in any script's case (Книги is книги), the translated names too.
                let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
                let taken = !built_in
                    && names.iter().any(|n| {
                        (same(n, name) || same(crate::i18n::t(n), name))
                            && !same(n, &own)
                            && !same(crate::i18n::t(n), &own)
                    });
                if taken {
                    let e = crate::i18n::t("There is already a category with this name");
                    winui::fit(
                        ui,
                        &p,
                        o.x + 98.0,
                        o.y + 211.0,
                        e,
                        winui::ERROR(),
                        o.x + 408.0,
                        "category-taken",
                    );
                }
                let valid = built_in || (!name.is_empty() && !taken);
                // A phone: the two big across the window.
                let (ok_at, cancel_at) = crate::app::phone::pair_or(
                    ui.ctx(),
                    o,
                    233.0,
                    420.0,
                    r(o, 254.0, 233.0, 73.0, 21.0),
                    r(o, 335.0, 233.0, 73.0, 21.0),
                );
                let ok = winui::button_light(
                    ui,
                    ok_at,
                    "OK",
                    if valid {
                        ButtonKind::Default
                    } else {
                        ButtonKind::Disabled
                    },
                    false,
                );
                // i18n: why OK is greyed in the category dialog
                let ok = winui::why_disabled(
                    ok,
                    name.is_empty() && !built_in,
                    "Type the category's name",
                )
                .clicked();
                let cancel =
                    winui::button_light(ui, cancel_at, "Cancel", ButtonKind::Normal, false)
                        .clicked();
                if cancel || winui::escape_pressed(ui) {
                    Outcome::Closed
                } else if valid && (ok || winui::enter_pressed(ui)) {
                    Outcome::Done(())
                } else {
                    Outcome::Open
                }
            },
        );
        match out {
            Outcome::Open => Outcome::Open,
            Outcome::Closed => Outcome::Closed,
            Outcome::Done(()) => Outcome::Done(CategoryEdit {
                target: self.target,
                name: self.name.trim().to_owned(),
                types: normalize_types(&self.types),
                sites: crate::model::split_sites(&self.sites).join(" "),
                folder: self.folder.trim().to_owned(),
            }),
        }
    }
}

impl CategoryDialog {
    /// On a phone: a sheet with Name, File types (their hint under it), Sites and Folder, full width,
    /// and its one action; a built-in category (General, Torrents) has its folder only. Back
    /// cancels it.
    fn phone(
        &mut self,
        ctx: &egui::Context,
        names: &[String],
        built_in: bool,
        title: &str,
        own: &str,
    ) -> Outcome<CategoryEdit> {
        use crate::phonekit::{self as kit, FormField, FormOut, Keyboard};
        let bare = crate::options::no_colon_text;
        let f = self.phone_form.get_or_insert_with(|| {
            let mut fields = Vec::new();
            if !built_in {
                fields.push(FormField::new(
                    bare(crate::i18n::t("Name:")),
                    &self.name,
                    Keyboard::Text,
                ));
                fields.push(
                    FormField::new(
                        bare(crate::i18n::t("File types:")),
                        &self.types,
                        Keyboard::Text,
                    )
                    .hint("MP4 MKV R0*"),
                );
                // #385: the sites it takes files from (empty: every site).
                fields.push(
                    FormField::new(bare(crate::i18n::t("Sites:")), &self.sites, Keyboard::Url)
                        .hint("a.com *.a.com"),
                );
            }
            fields.push(FormField::new(
                bare(crate::i18n::t("Folder:")),
                &self.folder,
                Keyboard::Url,
            ));
            let form = kit::Form::new(crate::i18n::t(title), fields, crate::i18n::t("Save"));
            if built_in {
                form
            } else {
                form.note(crate::i18n::t(
                    "Extensions separated by spaces, for example MP4 MKV R0*",
                ))
            }
        });
        match kit::form_sheet(ctx, egui::Id::unique("category-edit-phone"), f) {
            FormOut::Open => Outcome::Open,
            FormOut::Cancelled | FormOut::Delete => Outcome::Closed,
            FormOut::Done(v) => {
                let (name, types, sites, folder) = if built_in {
                    (
                        self.name.clone(),
                        self.types.clone(),
                        self.sites.clone(),
                        v.first().cloned().unwrap_or_default(),
                    )
                } else {
                    (
                        v.first().cloned().unwrap_or_default(),
                        v.get(1).cloned().unwrap_or_default(),
                        v.get(2).cloned().unwrap_or_default(),
                        v.get(3).cloned().unwrap_or_default(),
                    )
                };
                let name = name.trim().to_owned();
                let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
                let taken = !built_in
                    && names.iter().any(|n| {
                        (same(n, &name) || same(crate::i18n::t(n), &name))
                            && !same(n, own)
                            && !same(crate::i18n::t(n), own)
                    });
                if !built_in && name.is_empty() {
                    f.set_error(0, crate::i18n::t("Type the category's name").to_owned());
                    return Outcome::Open;
                }
                if taken {
                    f.set_error(
                        0,
                        crate::i18n::t("There is already a category with this name").to_owned(),
                    );
                    return Outcome::Open;
                }
                Outcome::Done(CategoryEdit {
                    target: self.target,
                    name,
                    types: normalize_types(&types),
                    sites: crate::model::split_sites(&sites).join(" "),
                    folder: folder.trim().to_owned(),
                })
            }
        }
    }
}

/// File types as the matching reads them: one extension per word, without the "." or "*."
/// people type (".mp4", "*.mp4"), commas and semicolons as spaces ("mp4, mkv"); a pattern's
/// own "*" (R0*) stays.
pub fn normalize_types(typed: &str) -> String {
    typed
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .map(|t| t.trim_start_matches("*.").trim_start_matches('.'))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod types_tests {
    #[test]
    fn typed_extensions_are_made_plain() {
        assert_eq!(
            super::normalize_types(".mp4, *.mkv;avi  R0*"),
            "mp4 mkv avi R0*"
        );
    }
}

/// Every category's name now, as shown (for the dialog's "already exists" check).
pub fn names() -> Vec<String> {
    Category::all().iter().map(|c| c.shown()).collect()
}

/// The edit `settings` hold for built-in `cat` (made when there is none).
fn builtin_entry(settings: &mut Settings, cat: Category) -> &mut BuiltinEdit {
    let at = match settings
        .builtin_categories
        .iter()
        .position(|e| e.category == cat)
    {
        Some(i) => i,
        None => {
            settings.builtin_categories.push(BuiltinEdit {
                category: cat,
                name: None,
                types: None,
                sites: None,
                deleted: false,
            });
            settings.builtin_categories.len() - 1
        }
    };
    &mut settings.builtin_categories[at]
}

/// Edits that say nothing any more (the shipped name and types, not deleted) go.
fn tidy_builtin(settings: &mut Settings) {
    settings
        .builtin_categories
        .retain(|e| e.name.is_some() || e.types.is_some() || e.sites.is_some() || e.deleted);
}

/// The five built-in categories by file type, as Restore lists them.
fn by_type() -> impl Iterator<Item = Category> {
    Category::BUILT_IN.into_iter().filter(|c| c.editable())
}

/// Apply an edit to `settings` (the app's, or Options' draft) and to the registry; returns the
/// category. A folder equal to the default one is stored as "none" (it follows Downloads).
pub fn apply(settings: &mut Settings, e: CategoryEdit, downloads: &Path) -> Category {
    let cat = match e.target {
        Target::Edit(c) if !c.editable() => c,
        Target::Edit(Category::Custom(id)) => {
            if let Some(c) = settings.custom_categories.iter_mut().find(|c| c.id == id) {
                // Its "Change folder … on last selected" goes with it (#3271).
                for (name, _) in &mut settings.category_change_folder {
                    if *name == c.name {
                        *name = e.name.clone();
                    }
                }
                c.name = e.name.clone();
                c.types = e.types.clone();
                c.sites = e.sites.clone();
            }
            Category::Custom(id)
        }
        // A built-in one by file type (#93): what equals the shipped one stays unsaid, so the
        // name keeps following the interface language.
        Target::Edit(c) => {
            let name = e.name.trim();
            let shipped_name = name == c.shipped_shown() || name == c.key().as_ref();
            let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
            let shipped_types = same(
                &normalize_types(&e.types),
                &normalize_types(&c.shipped_types_text()),
            );
            let entry = builtin_entry(settings, c);
            entry.name = (!shipped_name && !name.is_empty()).then(|| name.to_owned());
            entry.types = (!shipped_types).then(|| normalize_types(&e.types));
            entry.sites = (!e.sites.is_empty()).then(|| e.sites.clone());
            tidy_builtin(settings);
            settings.publish_categories();
            c
        }
        _ => {
            let id = settings
                .custom_categories
                .iter()
                .map(|c| c.id + 1)
                .max()
                .unwrap_or(1);
            settings.custom_categories.push(CustomCategory {
                id,
                name: e.name.clone(),
                types: e.types.clone(),
                sites: e.sites.clone(),
                folder: None,
            });
            Category::Custom(id)
        }
    };
    crate::model::set_custom(&settings.custom_categories);
    let typed = e.folder.trim_end_matches(['\\', '/']);
    let base = if cat == Category::General {
        std::borrow::Cow::Borrowed(downloads)
    } else {
        crate::model::default_downloads(downloads, &settings.category_dirs)
    };
    let default = cat.default_folder(&base).display().to_string();
    let own = (!typed.is_empty() && typed != default.trim_end_matches(['\\', '/']))
        .then(|| typed.to_owned());
    settings.set_category_dir(cat, own);
    crate::model::set_custom(&settings.custom_categories);
    cat
}

/// Delete a category: a user's goes, a built-in one by file type is marked deleted (#93); the
/// downloads still in it become General (`items`), files stay put. General and Torrents stay.
pub fn delete(settings: &mut Settings, cat: Category, items: &mut [crate::model::Item]) {
    match cat {
        Category::Custom(id) => {
            let key = cat.key();
            settings.category_change_folder.retain(|(c, _)| *c != *key);
            settings.custom_categories.retain(|c| c.id != id);
        }
        c if c.editable() => builtin_entry(settings, c).deleted = true,
        _ => return,
    }
    settings.publish_categories();
    for i in items {
        if i.category == cat {
            i.category = Category::General;
        }
    }
}

/// Options → Save to → Restore the built-in categories: the five by file type come back as
/// shipped (name, file types, folder); General, Torrents and the user's own stay as they are.
pub fn restore(settings: &mut Settings) {
    let keys: Vec<String> = by_type().map(|c| c.key().into_owned()).collect();
    settings
        .builtin_categories
        .retain(|e| !keys.iter().any(|k| *k == *e.category.key()));
    settings.category_dirs.retain(|(c, _)| !keys.contains(c));
    settings
        .category_change_folder
        .retain(|(c, _)| !keys.contains(c));
    settings.publish_categories();
}

/// "Compressed, Documents, Music, Programs, Video" in the interface language, for Restore's
/// question.
pub fn restored_names() -> String {
    by_type()
        .map(|c| c.shipped_shown())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    // Whole paths on the system the tests run on.
    const SONGS: &str = if cfg!(windows) {
        r"E:\Songs"
    } else {
        "/mnt/Songs"
    };
    const ALL: &str = if cfg!(windows) { r"F:\All" } else { "/mnt/All" };

    use super::*;

    /// Each category test starts with its own registry.
    fn registry() -> crate::model::IsolatedCategories {
        crate::model::isolate_categories()
    }

    #[test]
    fn initial_folders_preserve_existing_files_and_include_every_category() {
        let _turn = registry();
        let root = tempfile::tempdir().unwrap();
        let downloads = root.path().join("Downloads");
        let mut s = Settings::default();
        s.custom_categories.push(CustomCategory {
            id: 1,
            name: "Books".into(),
            types: "epub".into(),
            sites: String::new(),
            folder: None,
        });
        let keep = downloads.join("Video/keep.mp4");
        std::fs::create_dir_all(keep.parent().unwrap()).unwrap();
        std::fs::write(&keep, b"keep these bytes").unwrap();
        let folders = s.category_folders(&downloads);
        initialize_folders(&folders).unwrap();
        initialize_folders(&folders).unwrap();
        for cat in Category::BUILT_IN {
            assert!(cat.default_folder(&downloads).is_dir());
        }
        assert!(downloads.join("Books").is_dir());
        assert_eq!(std::fs::read(keep).unwrap(), b"keep these bytes");
    }

    #[test]
    fn initial_folders_include_general_when_every_named_category_is_elsewhere() {
        let _turn = registry();
        let root = tempfile::tempdir().unwrap();
        let downloads = root.path().join("Downloads");
        let mut settings = Settings::default();
        for category in Category::BUILT_IN {
            settings.set_category_dir(
                category,
                Some(
                    root.path()
                        .join(category.key().as_ref())
                        .display()
                        .to_string(),
                ),
            );
        }
        initialize_folders(&settings.category_folders(&downloads)).unwrap();
        assert!(downloads.is_dir());
        for category in Category::BUILT_IN {
            assert!(root.path().join(category.key().as_ref()).is_dir());
        }
    }

    #[test]
    fn initial_folders_follow_overrides_skip_deleted_and_ignore_options_drafts() {
        let _turn = registry();
        let root = tempfile::tempdir().unwrap();
        let downloads = root.path().join("unused");
        let general = root.path().join("all");
        let video = root.path().join("clips");
        let custom = root.path().join("books");
        let mut s = Settings::default();
        s.set_category_dir(Category::General, Some(general.display().to_string()));
        s.set_category_dir(Category::Video, Some(video.display().to_string()));
        s.builtin_categories.push(BuiltinEdit {
            category: Category::Documents,
            name: None,
            types: None,
            sites: None,
            deleted: true,
        });
        s.custom_categories.push(CustomCategory {
            id: 1,
            name: "Books".into(),
            types: "epub".into(),
            sites: String::new(),
            folder: Some(custom.display().to_string()),
        });
        let mut draft = s.clone();
        draft.custom_categories[0].folder =
            Some(root.path().join("draft-only").display().to_string());
        draft.publish_categories();
        initialize_folders(&s.category_folders(&downloads)).unwrap();
        assert!(custom.is_dir());
        assert!(video.is_dir());
        assert!(general.join("Music").is_dir());
        assert!(!general.join("Documents").exists());
        assert!(!general.join("Video").exists());
        assert!(!root.path().join("draft-only").exists());
        assert!(!downloads.exists());
    }

    #[test]
    fn initial_folders_make_no_relative_folder() {
        let root = tempfile::tempdir().unwrap();
        let made = root.path().join("Music");
        let relative = std::path::PathBuf::from("mdm-relative-category-test");
        initialize_folders(&[relative.clone(), made.clone()]).unwrap();
        assert!(made.is_dir());
        assert!(
            !relative.exists(),
            "a relative folder isn't made in the current folder"
        );
    }

    #[test]
    fn initial_folders_continue_after_a_conflict_and_can_retry() {
        let root = tempfile::tempdir().unwrap();
        let blocked = root.path().join("Video");
        let other = root.path().join("Music");
        std::fs::write(&blocked, b"keep me").unwrap();
        let paths = vec![blocked.clone(), other.clone()];
        let error = initialize_folders(&paths).unwrap_err();
        assert!(error.contains("Video"));
        assert!(other.is_dir());
        assert_eq!(std::fs::read(&blocked).unwrap(), b"keep me");
        std::fs::remove_file(&blocked).unwrap();
        initialize_folders(&paths).unwrap();
        assert!(blocked.is_dir());
    }

    #[test]
    fn added_category_is_prepared_after_initial_setup() {
        let _turn = registry();
        let root = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        initialize_folders(&s.category_folders(root.path())).unwrap();
        s.category_folders_initialized = true;
        let before = s.clone();
        apply(
            &mut s,
            CategoryEdit {
                target: Target::New,
                name: "Books".into(),
                types: "epub".into(),
                sites: String::new(),
                folder: String::new(),
            },
            root.path(),
        );
        assert!(s.categories_added_since(&before));
        initialize_folders(&s.category_folders(root.path())).unwrap();
        assert!(root.path().join("Books").is_dir());
        assert!(!before.categories_added_since(&s));
    }

    #[test]
    fn restoring_a_category_schedules_its_folder_but_unchanged_settings_do_not() {
        let mut before = Settings::default();
        before.builtin_categories.push(BuiltinEdit {
            category: Category::Video,
            name: None,
            types: None,
            sites: None,
            deleted: true,
        });
        assert!(!before.categories_added_since(&before));
        let mut after = before.clone();
        after.builtin_categories.clear();
        assert!(after.categories_added_since(&before));
    }

    #[test]
    fn category_tests_do_not_observe_another_threads_registry() {
        let _turn = registry();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let other = barrier.clone();
        let worker = std::thread::spawn(move || {
            let _other_registry = crate::model::isolate_categories();
            crate::model::set_builtin(&[BuiltinEdit {
                category: Category::Video,
                name: None,
                types: None,
                sites: None,
                deleted: true,
            }]);
            other.wait();
            other.wait();
            crate::model::set_builtin(&[]);
        });
        barrier.wait();
        let video_was_deleted = Category::Video.deleted();
        barrier.wait();
        worker.join().unwrap();
        assert!(
            !video_was_deleted,
            "another test's registry changed this one"
        );
    }

    fn edit(cat: Category, name: &str, types: &str, folder: &str) -> CategoryEdit {
        CategoryEdit {
            target: Target::Edit(cat),
            name: name.into(),
            types: types.into(),
            sites: String::new(),
            folder: folder.into(),
        }
    }

    #[test]
    fn a_built_in_one_takes_a_name_types_and_folder() {
        let _turn = registry();
        let mut s = Settings::default();
        s.publish_categories();
        let downloads = Path::new(r"C:\Users\u\Downloads");
        apply(
            &mut s,
            edit(Category::Music, "Songs", "MP3 FLAC", SONGS),
            downloads,
        );
        assert_eq!(Category::Music.label(), "Songs");
        assert_eq!(Category::Music.shown(), "Songs", "kept as typed");
        assert_eq!(
            Category::Music.key(),
            "Music",
            "settings still know it as Music"
        );
        assert_eq!(Category::of("a.flac"), Category::Music);
        assert_eq!(
            Category::of("a.wav"),
            Category::General,
            "WAV was taken off"
        );
        assert_eq!(s.category_dir(Category::Music, downloads), Path::new(SONGS));
        assert_eq!(
            Category::Music.default_folder(downloads),
            downloads.join("Music"),
            "renaming moves no folder"
        );
        // Typing the shipped name and types back is as shipped: nothing kept.
        let shipped = Category::Music.shipped_types_text();
        apply(
            &mut s,
            edit(Category::Music, "Music", &shipped, ""),
            downloads,
        );
        assert!(
            s.builtin_categories.is_empty(),
            "{:?}",
            s.builtin_categories
        );
        assert_eq!(Category::of("a.wav"), Category::Music);
        s = Settings::default();
        s.publish_categories();
    }

    #[test]
    fn a_deleted_built_in_one_takes_no_files_and_restore_brings_it_back() {
        let _turn = registry();
        let mut s = Settings::default();
        s.publish_categories();
        let downloads = Path::new(r"C:\d");
        apply(
            &mut s,
            edit(Category::Video, "Films", "MKV", r"E:\Films"),
            downloads,
        );
        let mut items: Vec<crate::model::Item> = Vec::new();
        delete(&mut s, Category::Video, &mut items);
        assert!(Category::Video.deleted());
        assert!(!Category::all().contains(&Category::Video));
        assert_eq!(Category::of("film.mkv"), Category::General);
        assert_eq!(
            Category::of("film.mp4"),
            Category::General,
            "its shipped types go too"
        );
        // General and Torrents can't be deleted.
        delete(&mut s, Category::General, &mut items);
        delete(&mut s, Category::Torrents, &mut items);
        assert!(!Category::General.deleted() && !Category::Torrents.deleted());
        assert!(!Category::General.editable() && !Category::Torrents.editable());
        // A user's own and General's folder survive Restore.
        let books = apply(
            &mut s,
            CategoryEdit {
                target: Target::New,
                name: "Books".into(),
                types: "EPUB".into(),
                sites: String::new(),
                folder: String::new(),
            },
            downloads,
        );
        s.set_category_dir(Category::General, Some(ALL.into()));
        restore(&mut s);
        assert!(!Category::Video.deleted());
        assert_eq!(Category::Video.label(), "Video");
        assert_eq!(Category::of("film.mp4"), Category::Video);
        assert_eq!(
            s.category_dir(Category::Video, downloads),
            Path::new(ALL).join("Video")
        );
        assert_eq!(s.category_dir(Category::General, downloads), Path::new(ALL));
        assert!(Category::all().contains(&books));
        s = Settings::default();
        s.publish_categories();
    }

    #[test]
    fn old_settings_without_edits_still_load() {
        let s: Settings = serde_json::from_str(r#"{"category_dirs":[["Music","E:\\M"]]}"#).unwrap();
        assert!(s.builtin_categories.is_empty());
        let e: BuiltinEdit =
            serde_json::from_str(r#"{"category":"Music","deleted":true}"#).unwrap();
        assert!(e.deleted && e.name.is_none() && e.types.is_none());
    }

    #[test]
    fn a_new_category_takes_its_files_and_folder() {
        let _turn = registry();
        let mut s = Settings::default();
        let downloads = Path::new(r"C:\Users\u\Downloads");
        let e = CategoryEdit {
            target: Target::New,
            name: "Books".into(),
            types: "EPUB MOBI".into(),
            sites: String::new(),
            folder: String::new(),
        };
        let cat = apply(&mut s, e, downloads);
        assert!(cat.is_custom());
        assert_eq!(Category::of("novel.epub"), cat, "its file types come first");
        assert_eq!(Category::of("a.zip"), Category::Compressed);
        assert_eq!(cat.label(), "Books");
        assert_eq!(cat.folder(downloads), downloads.join("Books"));
        // A folder of its own.
        let e = CategoryEdit {
            target: Target::Edit(cat),
            name: "Books".into(),
            types: "EPUB".into(),
            sites: String::new(),
            folder: r"D:\Library".into(),
        };
        apply(&mut s, e, downloads);
        assert_eq!(cat.folder(downloads), Path::new(r"D:\Library"));
        assert_eq!(
            Category::of("x.mobi"),
            Category::Documents,
            "MOBI was taken off: the built-in Documents has it (#1725)"
        );
        let mut items: Vec<crate::model::Item> = Vec::new();
        delete(&mut s, cat, &mut items);
        assert_eq!(Category::of("novel.epub"), Category::Documents);
        crate::model::set_custom(&[]);
    }

    /// #385: a category that names sites takes its file types only from those hosts; the same
    /// file from another site goes where it would have gone anyway.
    #[test]
    fn a_category_can_be_limited_to_sites() {
        let _turn = registry();
        // A link with no page: its own address is its site.
        let of = |name: &str, url: &str| {
            Category::of_site(name, crate::model::site_host(None, None, url).as_deref())
        };
        let mut s = Settings::default();
        let downloads = Path::new(r"C:\Users\u\Downloads");
        let e = CategoryEdit {
            target: Target::New,
            name: "Site videos".into(),
            types: "MP4".into(),
            sites: "https://www.a.com/x *.a.com".into(),
            folder: String::new(),
        };
        let cat = apply(&mut s, e, downloads);
        assert_eq!(
            cat.sites(),
            ["a.com", "*.a.com"],
            "the sites are read as hosts"
        );
        assert_eq!(of("film.mp4", "https://a.com/watch/1"), cat);
        assert_eq!(of("film.mp4", "https://x.a.com/watch/1"), cat);
        assert_eq!(
            of("film.mp4", "https://b.com/watch/1"),
            Category::Video,
            "another site's mp4 goes to Video, as it always did"
        );
        assert_eq!(
            of("film.mp4", "magnet:?xt=urn:btih:x"),
            Category::Video,
            "an address with no host cannot be a site's"
        );
        assert_eq!(
            of("film.zip", "https://a.com/watch/1"),
            Category::Compressed,
            "a file type it does not list goes to that type's own category"
        );
        // Naming no site takes the file from anywhere, as before.
        let e = CategoryEdit {
            target: Target::Edit(cat),
            name: "Site videos".into(),
            types: "MP4".into(),
            sites: String::new(),
            folder: String::new(),
        };
        apply(&mut s, e, downloads);
        assert_eq!(of("film.mp4", "https://b.com/watch/1"), cat);
        crate::model::set_custom(&[]);
    }

    /// #385, #1303's rule: the site is the page the download was started from (the browser's
    /// page, else its Referer), and the file's own host only when there is no page. A video's
    /// own address is a streaming host's, a file host hands out a CDN link.
    #[test]
    fn a_site_is_the_page_not_the_file() {
        use crate::model::site_host;
        let _turn = registry();
        let mut s = Settings::default();
        let downloads = Path::new(r"C:\Users\u\Downloads");
        let youtube = apply(
            &mut s,
            CategoryEdit {
                target: Target::New,
                name: "Tube".into(),
                types: "MP4".into(),
                sites: "*.youtube.com".into(),
                folder: String::new(),
            },
            downloads,
        );
        let cdn = apply(
            &mut s,
            CategoryEdit {
                target: Target::New,
                name: "Mirror".into(),
                types: "ZIP".into(),
                sites: "cdn.example.net".into(),
                folder: String::new(),
            },
            downloads,
        );
        let video = "https://rr1---sn.googlevideo.com/videoplayback?id=1";
        let of = |name: &str, page: Option<&str>, referer: Option<&str>, url: &str| {
            Category::of_site(name, site_host(page, referer, url).as_deref())
        };
        // Started from YouTube, the file comes from googlevideo.com: the page decides.
        let watch = Some("https://www.youtube.com/watch?v=1");
        assert_eq!(of("clip.mp4", watch, None, video), youtube);
        assert_eq!(
            of("clip.mp4", None, watch, video),
            youtube,
            "the Referer too"
        );
        assert_eq!(
            of(
                "clip.mp4",
                Some("https://m.youtube.com/"),
                Some("https://x.test/"),
                video
            ),
            youtube,
            "the page before the Referer"
        );
        // A page no category names: the file's CDN host is not the site.
        let news = Some("https://news.test/story");
        assert_eq!(
            of("a.zip", news, None, "https://cdn.example.net/a.zip"),
            Category::Compressed
        );
        assert_eq!(of("clip.mp4", news, None, video), Category::Video);
        // No page at all (a link pasted into Add URL): the file's host is read.
        assert_eq!(
            of("a.zip", None, None, "https://cdn.example.net/a.zip"),
            cdn
        );
        // A page that is not an address with a host leaves it to the next.
        assert_eq!(
            of(
                "a.zip",
                Some("about:blank"),
                None,
                "https://cdn.example.net/a.zip"
            ),
            cdn
        );
        s.custom_categories.clear();
        crate::model::set_custom(&[]);
    }

    /// #385: a built-in category by file type (#93) can be limited to sites as well; the same
    /// file from another site then has no category of its type and goes to General. Restore
    /// brings it back as shipped, every site again.
    #[test]
    fn a_built_in_category_can_be_limited_to_sites() {
        use crate::model::site_host;
        let _turn = registry();
        let mut s = Settings::default();
        let downloads = Path::new(r"C:\Users\u\Downloads");
        let of =
            |name: &str, url: &str| Category::of_site(name, site_host(None, None, url).as_deref());
        apply(
            &mut s,
            CategoryEdit {
                target: Target::Edit(Category::Video),
                name: Category::Video.shipped_shown(),
                types: Category::Video.shipped_types_text(),
                sites: "a.com".into(),
                folder: String::new(),
            },
            downloads,
        );
        assert_eq!(Category::Video.sites(), ["a.com"], "kept, not dropped");
        assert_eq!(
            CategoryDialog::edit(Category::Video, downloads).sites,
            "a.com",
            "Edit... shows it again"
        );
        assert_eq!(of("film.mp4", "https://a.com/f.mp4"), Category::Video);
        assert_eq!(of("film.mp4", "https://b.com/f.mp4"), Category::General);
        restore(&mut s);
        assert!(Category::Video.sites().is_empty());
        assert_eq!(of("film.mp4", "https://b.com/f.mp4"), Category::Video);
        crate::model::set_builtin(&[]);
    }

    /// #385: a site typed as people read it (`bücher.example`) matches the address, which
    /// spells it in ASCII (`xn--bcher-kva.example`); case and a trailing dot don't matter.
    #[test]
    fn a_site_in_another_script_matches_its_address() {
        use crate::model::site_host;
        let _turn = registry();
        let mut s = Settings::default();
        let downloads = Path::new(r"C:\Users\u\Downloads");
        let cat = apply(
            &mut s,
            CategoryEdit {
                target: Target::New,
                name: "Books".into(),
                types: "EPUB".into(),
                sites: "*.Bücher.example".into(),
                folder: String::new(),
            },
            downloads,
        );
        for url in [
            "https://bücher.example/a.epub",
            "https://www.xn--bcher-kva.example./a.epub",
            "https://shop.BÜCHER.example/a.epub",
        ] {
            let host = site_host(None, None, url);
            assert_eq!(Category::of_site("a.epub", host.as_deref()), cat, "{url}");
        }
        let host = site_host(None, None, "https://buecher.example/a.epub");
        assert_eq!(
            Category::of_site("a.epub", host.as_deref()),
            Category::Documents
        );
        s.custom_categories.clear();
        crate::model::set_custom(&[]);
    }

    #[test]
    fn torrents_have_a_folder_but_no_file_types() {
        let _turn = registry();
        let downloads = Path::new(r"C:\d");
        assert_eq!(
            Category::Torrents.folder(downloads),
            downloads.join("Torrents")
        );
        assert_eq!(Category::of("ubuntu.iso.torrent"), Category::General);
        assert!(Category::all().contains(&Category::Torrents));
    }

    /// #1063: `Category::of` works from rules built once, no longer from every category's
    /// types listed again for each name; it answers as before for every name, with the shipped
    /// categories, the user's (first, wildcards, `*.` and `.` written types) and edited or
    /// deleted built-in ones, and follows each change at once.
    #[test]
    fn a_names_category_is_as_before_whatever_the_categories() {
        let _turn = registry();
        let shipped: Vec<String> = Category::BUILT_IN
            .iter()
            .flat_map(|c| {
                c.shipped_types_text()
                    .split(' ')
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .filter(|t| !t.is_empty())
            .collect();
        assert!(shipped.len() > 40, "{shipped:?}");
        let mut names: Vec<String> = vec![
            "README".into(),
            "a.".into(),
            ".hidden".into(),
            "archive.tar.gz".into(),
            "movie.part.r01".into(),
            "movie.R15".into(),
            "movie.r2".into(),
            "x.mp".into(),
            "x.mp4v".into(),
            "x.ts".into(),
            "x.tsv".into(),
            "x.tsa".into(),
            "novel.EPUB".into(),
            "novel.mobi".into(),
            "notes.azw3".into(),
            "song.flac".into(),
            "photo.jpeg".into(),
            "été.ÉPUB".into(),
            "名前.MP3".into(),
            "x.unknown".into(),
        ];
        for t in &shipped {
            let t = t.trim_end_matches('*');
            names.push(format!("file.{}", t.to_ascii_lowercase()));
            names.push(format!("file.{t}"));
            names.push(format!("file.{t}9"));
        }
        let same = |when: &str| {
            for n in &names {
                assert_eq!(Category::of(n), Category::of_as_before(n), "{n} ({when})");
            }
        };
        crate::model::set_custom(&[]);
        crate::model::set_builtin(&[]);
        same("as shipped");
        assert_eq!(Category::of("a.ZIP"), Category::Compressed);
        assert_eq!(Category::of("movie.R15"), Category::Compressed);
        assert_eq!(Category::of("novel.epub"), Category::Documents);

        let changes = crate::model::categories_changed();
        let custom = |id: u32, name: &str, types: &str| CustomCategory {
            id,
            name: name.into(),
            types: types.into(),
            sites: String::new(),
            folder: None,
        };
        crate::model::set_custom(&[
            custom(1, "Books", "EPUB *.mobi, .azw3"),
            custom(2, "Parts", "R1* 7Z"),
            custom(3, "Empty", ""),
            custom(4, "Players", "mp*"),
        ]);
        assert!(crate::model::categories_changed() > changes);
        same("the user's categories");
        assert_eq!(Category::of("novel.EPUB"), Category::Custom(1));
        assert_eq!(Category::of("notes.azw3"), Category::Custom(1));
        assert_eq!(Category::of("movie.R15"), Category::Custom(2), "first");
        assert_eq!(Category::of("movie.part.r01"), Category::Compressed);
        assert_eq!(Category::of("song.mp3"), Category::Custom(4));

        crate::model::set_builtin(&[
            BuiltinEdit {
                category: Category::Video,
                name: None,
                types: None,
                sites: None,
                deleted: true,
            },
            BuiltinEdit {
                category: Category::Music,
                name: Some("Songs".into()),
                types: Some("FLAC WAV".into()),
                sites: None,
                deleted: false,
            },
            BuiltinEdit {
                category: Category::Documents,
                name: Some("Papers".into()),
                types: None,
                sites: None,
                deleted: false,
            },
        ]);
        same("edited and deleted built-in ones");
        assert_eq!(Category::of("film.mkv"), Category::General, "Video deleted");
        assert_eq!(Category::of("song.flac"), Category::Music);
        assert_eq!(Category::of("song.wma"), Category::General);
        assert_eq!(Category::of("manual.pdf"), Category::Documents);

        // Back as shipped: the rules follow.
        crate::model::set_custom(&[]);
        crate::model::set_builtin(&[]);
        same("as shipped again");
        assert_eq!(Category::of("film.mkv"), Category::Video);
        assert_eq!(Category::of("novel.epub"), Category::Documents);
        // The same lists again change nothing.
        let changes = crate::model::categories_changed();
        crate::model::set_custom(&[]);
        crate::model::set_builtin(&[]);
        assert_eq!(crate::model::categories_changed(), changes);
    }

    /// #1725: the files people download today that IDM's lists leave to General go to a
    /// built-in category as shipped, each type in one category only.
    #[test]
    fn todays_downloads_have_a_built_in_category() {
        let _turn = registry();
        crate::model::set_custom(&[]);
        crate::model::set_builtin(&[]);
        let by_type: Vec<(Category, &[&str])> = vec![
            (
                Category::Programs,
                &[
                    "exe",
                    "msi",
                    "apk",
                    "apks",
                    "xapk",
                    "aab",
                    "ipa",
                    "appimage",
                    "deb",
                    "rpm",
                    "flatpak",
                    "snap",
                    "msix",
                    "msixbundle",
                    "appx",
                    "appxbundle",
                    "dmg",
                    "pkg",
                    "run",
                    "jar",
                ],
            ),
            (
                Category::Compressed,
                &[
                    "zip", "7z", "tar", "iso", "img", "vhd", "vhdx", "vmdk", "qcow2", "xz", "zst",
                    "lz", "lzma", "lz4", "tgz", "tbz2", "txz", "cab", "wim", "esd",
                ],
            ),
            (
                Category::Documents,
                &[
                    "pdf", "docx", "xls", "xlsx", "epub", "mobi", "azw3", "djvu", "odt", "ods",
                    "odp", "md", "csv",
                ],
            ),
            (
                Category::Video,
                &["mp4", "mkv", "webm", "m2ts", "mts", "ts"],
            ),
            (Category::Music, &["mp3", "opus", "flac", "m4b", "aiff"]),
        ];
        for (cat, types) in by_type {
            for t in types {
                assert_eq!(Category::of(&format!("file.{t}")), cat, "{t}");
                let upper = t.to_ascii_uppercase();
                assert_eq!(Category::of(&format!("file.{upper}")), cat, "{upper}");
            }
        }
        // A page, a script, a picture: still General.
        for name in ["index.html", "notes.txt", "photo.jpg", "a.png", "x.json"] {
            assert_eq!(Category::of(name), Category::General, "{name}");
        }
        // No type in two built-in categories (the first would take it from the other).
        let mut seen: Vec<(String, Category)> = Vec::new();
        for c in Category::BUILT_IN {
            for t in c.shipped_types_text().split(' ').filter(|t| !t.is_empty()) {
                if let Some((_, other)) = seen.iter().find(|(s, _)| s == t) {
                    panic!("{t} in {other:?} and {c:?}");
                }
                seen.push((t.to_owned(), c));
            }
        }
    }

    /// #1725: a built-in category whose types the user never changed (no edit saved) takes the
    /// new ones at once; one they edited keeps their list, until Restore brings today's back.
    #[test]
    fn an_edited_list_stays_and_an_untouched_one_gains_the_new_types() {
        let _turn = registry();
        // Settings as an earlier version saved them: Compressed retyped, Programs renamed only,
        // Music untouched.
        let mut s: Settings = serde_json::from_str(
            r#"{"builtin_categories":[
                {"category":"Compressed","types":"ZIP RAR 7Z"},
                {"category":"Programs","name":"Apps"}
            ]}"#,
        )
        .unwrap();
        s.publish_categories();
        assert_eq!(
            Category::Compressed.types_text(),
            "ZIP RAR 7Z",
            "the user's list"
        );
        assert_eq!(
            Category::of("disk.iso"),
            Category::General,
            "not added to theirs"
        );
        assert_eq!(Category::of("a.7z"), Category::Compressed);
        assert_eq!(
            Category::of("app.apk"),
            Category::Programs,
            "renamed, types as shipped"
        );
        assert_eq!(Category::Programs.label(), "Apps");
        assert!(Category::Programs.types_text().contains("APK"));
        assert_eq!(Category::of("song.flac"), Category::Music);
        // Saving Programs again unchanged keeps no types: it goes on following the shipped list.
        let downloads = Path::new(r"C:\d");
        let shipped = Category::Programs.shipped_types_text();
        apply(
            &mut s,
            edit(Category::Programs, "Apps", &shipped, ""),
            downloads,
        );
        let programs = s
            .builtin_categories
            .iter()
            .find(|e| e.category == Category::Programs)
            .unwrap();
        assert!(programs.types.is_none(), "{programs:?}");
        // Restore: today's lists for every built-in category.
        restore(&mut s);
        assert_eq!(Category::of("disk.iso"), Category::Compressed);
        assert_eq!(
            Category::Compressed.types_text(),
            Category::Compressed.shipped_types_text()
        );
        assert!(s.builtin_categories.is_empty());
        s = Settings::default();
        s.publish_categories();
    }
}
