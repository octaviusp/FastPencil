use std::path::Path;

use super::*;
use crate::components;

fn generate_all(name: &str, language: Language) -> Generated {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(name);
    let file = FigFile::open(&path).unwrap();
    let catalog = components::list(&file).unwrap();
    let targets: Vec<_> = catalog.iter().map(|c| c.record).collect();
    generate(&file, &catalog, &targets, language).unwrap()
}

fn read<'a>(generated: &'a Generated, path: &str) -> &'a str {
    let file = generated.files.iter().find(|file| file.path == path).unwrap_or_else(|| panic!("no {path}"));
    std::str::from_utf8(&file.contents).unwrap()
}

#[test]
fn writes_a_variant_set_with_slot_and_uses_components_instead_of_copying_them() {
    let generated = generate_all("slots.fig", Language::React);
    let panel = read(&generated, "Panel.tsx");
    assert!(panel.contains("size?: 'small' | 'large'"), "{panel}");
    assert!(panel.contains("content?: ReactNode"), "{panel}");
    assert!(panel.contains("data-size={size}"), "{panel}");
    assert!(read(&generated, "Item.tsx").contains("export function Item("));
    assert!(read(&generated, "List.tsx").contains("items?: ReactNode"));
}

#[test]
fn imports_the_components_it_uses() {
    let generated = generate_all("gold-preview.fig", Language::React);
    let modules = generated.files.iter().filter(|file| file.path.ends_with(".tsx"));
    let imports = modules.filter(|file| String::from_utf8_lossy(&file.contents).contains("import { ")).count();
    assert!(imports > 0);
}

#[test]
fn is_the_same_every_time() {
    for language in [Language::React, Language::Html] {
        let (a, b) = (generate_all("slots.fig", language), generate_all("slots.fig", language));
        let flat = |g: &Generated| g.files.iter().map(|f| (f.path.clone(), f.contents.clone())).collect::<Vec<_>>();
        assert_eq!(flat(&a), flat(&b));
    }
}

#[test]
fn writes_every_fixture_without_float_noise_or_unused_classes() {
    for name in ["slots.fig", "variable-override-precedence.fig", "gold-preview.fig"] {
        let generated = generate_all(name, Language::React);
        for file in &generated.files {
            let text = String::from_utf8_lossy(&file.contents);
            assert!(!text.contains(".000001") && !text.contains(".999999"), "{name} {}", file.path);
            let Some(component) = file.path.strip_suffix(".module.css") else { continue };
            let module = read(&generated, &format!("{component}.tsx"));
            // Every class any selector names, comma-joined selectors and hooks included.
            let selectors = text.lines().filter(|line| line.ends_with('{') || line.ends_with(','));
            for after in selectors.flat_map(|line| line.split('.').skip(1)) {
                let class: String = after.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                assert!(module.contains(&format!("styles.{class}")), "{name} {component}: unused .{class}");
            }
        }
    }
}

#[test]
fn hooks_each_repainted_layer_once() {
    let generated = generate_all("gold-preview.fig", Language::React);
    let css = read(&generated, "Button.module.css");
    let mut seen = std::collections::BTreeMap::new();
    let mut selectors = Vec::new();
    for line in css.lines() {
        if let Some(selector) = line.strip_suffix(" {").or_else(|| line.strip_suffix(',')) {
            selectors.push(selector);
        } else if line.starts_with("  color:") {
            for selector in selectors.iter().filter(|s| s.contains("data-part")) {
                assert_eq!(*seen.entry((*selector).to_owned()).or_insert(line), line, "two colors for {selector}");
            }
        } else if line == "}" {
            selectors.clear();
        }
    }
    assert!(!seen.is_empty());
}

/// The code for the named layers of a design made by an edit script.
fn generate_script(script: &str, names: &[&str], language: Language) -> Generated {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("fastpencil-code-{}-{made}.fig", std::process::id()));
    let _ = std::fs::remove_file(&path);
    FigFile::create(&path).unwrap();
    let mut file = FigFile::open_to_edit(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    crate::edit::run(&mut file, script).unwrap();
    let catalog = components::list(&file).unwrap();
    let targets: Vec<_> = names.iter().flat_map(|name| crate::select::records(&crate::select::Outline::new(&file), name)).collect();
    generate(&file, &catalog, &targets, language).unwrap()
}

/// The declarations of the rule whose selector ends as given.
fn rule<'a>(css: &'a str, selector: &str) -> &'a str {
    let head = format!("{selector} {{\n");
    let at = css.find(&head).unwrap_or_else(|| panic!("no {selector} in {css}")) + head.len();
    &css[at..at + css[at..].find('}').unwrap()]
}

#[test]
fn a_dark_screen_and_a_filled_copy_export_as_designed() {
    let script = "token paper #FFFFFF Dark=#000000; new frame Row in \"Page 1\" layout=row w=100 h=20 fill=$paper; component Row
        new frame Night in \"Page 1\" x=300 layout=column w=200 h=100 fill=$paper mode=Dark; use Row in Night w=fill
        new frame Day in \"Page 1\" x=600 layout=column w=200 h=100 fill=$paper; use Row in Day mode=Dark";
    let generated = generate_script(script, &["Night", "Day"], Language::React);
    let night = read(&generated, "Night.tsx");
    assert!(night.contains("data-theme=\"dark\""), "{night}");
    assert!(read(&generated, "Night.module.css").contains("width: auto"));
    // Only the copy is dark there, and what is around it stays light.
    let day = read(&generated, "Day.tsx");
    let (around, copy) = (day.find("<div").unwrap(), day.find("data-theme").unwrap());
    assert!(day[around..copy].matches("<div").count() == 2 && day[copy..].contains("<Row"), "{day}");
    assert!(!read(&generated, "Row.tsx").contains("data-theme"));
    assert!(read(&generated, "tokens.css").contains("[data-theme=\"light\"]"));
}

/// A chip, a card that uses it, and a screen that uses the card.
const NESTED: &str = "new frame Chip in \"Page 1\" layout=row w=80 h=hug padding=\"4 8\" fill=#111111; new text Word in Chip text=Hi fontSize=12 lineHeight=16px; component Chip
    new frame Card in \"Page 1\" x=300 layout=column w=200 h=hug padding=10 gap=6 fill=#222222; new text Price in Card text=$9 fontSize=20 lineHeight=24px; use Chip in Card; component Card
    new frame Screen in \"Page 1\" x=600 layout=column w=400 h=400; use Card in Screen; use Card in Screen w=fill padding=20 gap=2;";

#[test]
fn a_copy_keeps_the_type_size_and_padding_it_sets_at_any_depth() {
    let script = format!("{NESTED} set @8/Price fontSize=40 lineHeight=44px; set @8/Chip w=fill; set @8/Chip/Word fontSize=18");
    let generated = generate_script(&script, &["Screen"], Language::Html);
    let css = read(&generated, "Screen.css");
    let copy = rule(css, ".screen__card");
    assert!(copy.contains("gap: 2px;") && copy.contains("padding: 20px;") && copy.contains("align-self: stretch;") && copy.contains("width: auto;"), "{copy}");
    assert_eq!(rule(css, "[data-part=\"card-price\"]"), "  font-size: 40px;\n  line-height: 44px;\n");
    let chip = rule(css, ".screen__card [data-part=\"card-chip\"]");
    assert!(chip.contains("align-self: stretch;") && !chip.contains("background"), "{chip}");
    assert!(rule(css, "[data-part=\"card-chip\"] [data-part=\"chip-word\"]").contains("font-size: 18px;"));
    // The copy that changes nothing says nothing, and each component is still written once.
    assert!(!css.contains(".screen__card2"), "{css}");
    assert!(read(&generated, "Screen.html").contains("<div class=\"card__root\">"));
    let react = generate_script(&script, &["Screen"], Language::React);
    assert_eq!(read(&react, "Screen.tsx").matches("<Card").count(), 2);
    assert!(!read(&react, "Screen.tsx").contains("$9"));
}

#[test]
fn a_list_of_copies_sizes_each_copy_and_not_its_item() {
    let script = "new frame Pad in \"Page 1\" layout=column w=150 h=130 padding=16 fill=#111111; component Pad
        new frame Row in \"Page 1\" x=300 layout=row w=600 h=100 gap=10; use Pad in Row w=fill h=fill; use Pad in Row w=fill h=fill";
    let generated = generate_script(script, &["Row"], Language::Html);
    let css = read(&generated, "Row.css");
    assert_eq!(rule(css, ".row__item"), "  display: contents;\n");
    assert_eq!(css.matches("display: contents").count(), 1);
    let pad = rule(css, ".row__pad");
    assert!(pad.contains("flex: 1 1 0;") && pad.contains("width: auto;") && pad.contains("height: auto;"), "{pad}");
}

#[test]
fn items_that_fill_a_row_share_it_evenly_whatever_their_padding() {
    let script = "new frame Row in \"Page 1\" layout=row w=600 h=100; new frame Padded in Row layout=row w=fill h=fill padding=\"0 16\"; new frame Bare in Row layout=row w=fill h=fill";
    let generated = generate_script(script, &["Row"], Language::Html);
    let css = read(&generated, "Row.css");
    assert!(rule(css, ".row__padded").contains("flex: 1 1 32px;") && rule(css, ".row__bare").contains("flex: 1 1 32px;"), "{css}");
}

#[test]
fn what_a_copy_puts_in_a_slot_is_passed_to_it() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/slots.fig");
    let mut file = FigFile::open_to_edit(&path).unwrap();
    crate::edit::run(&mut file, "new frame Host in \"Slots fixture\" x=3000 w=700 h=300; mv 14:38 in Host; mv 14:82 in Host").unwrap();
    let catalog = components::list(&file).unwrap();
    let targets = crate::select::records(&crate::select::Outline::new(&file), "Host");
    let generated = generate(&file, &catalog, &targets, Language::React).unwrap();
    let host = read(&generated, "Host.tsx");
    assert!(host.contains("content={") && host.contains("Added text"), "{host}");
    assert!(host.contains("items={") && host.matches("<Item").count() == 2, "{host}");
}

#[test]
fn a_variant_picks_its_look_without_outweighing_the_use_of_it() {
    let generated = generate_all("gold-preview.fig", Language::React);
    let sheets = generated.files.iter().filter(|file| file.path.ends_with(".module.css")).map(|file| std::str::from_utf8(&file.contents).unwrap());
    let picks: Vec<&str> = sheets.flat_map(str::lines).filter(|line| line.starts_with(".root") && line.contains("=\"")).filter(|line| !line.contains("data-part")).collect();
    assert!(!picks.is_empty() && picks.iter().all(|line| line.contains(":where([data-")), "{picks:?}");
}
