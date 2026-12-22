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
    for language in [Language::React, Language::Tailwind, Language::Html] {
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

#[test]
fn tailwind_names_tokens_by_their_kind_and_keeps_every_mode() {
    let script = "token \"Color/Accent\" #4F46E5 Dark=#A5B4FC; token \"Surface/Paper\" #FFFFFF Dark=#000000; token \"Radius/Card\" 10; token \"Spacing/16\" 16; token \"Color/Base\" #111111; token Spacing 6
        new frame Card in \"Page 1\" layout=column w=200 h=100 fill=$Color/Accent radius=$Radius/Card padding=$Spacing/16 gap=$Spacing stroke=$Surface/Paper; new text Word in Card text=Hi fontSize=16 lineHeight=24px fill=$Color/Base";
    let generated = generate_script(script, &["Card"], Language::Tailwind);
    let card = read(&generated, "Card.tsx");
    // `p-16` and `text-base` are Tailwind's own, so those tokens go by their variable.
    for class in ["bg-accent", "rounded-card", "border-surface-paper", "p-(--spacing-16)", "gap-design-spacing", "text-(--color-base)", "text-[16px]"] {
        assert!(card.contains(class), "no {class} in {card}");
    }
    let theme = read(&generated, "theme.css");
    let inline = &theme[theme.find("@theme inline {").unwrap()..];
    assert!(theme.contains("@import \"tailwindcss\";") && theme.contains("[data-theme=\"dark\"] {\n  --color-accent: #a5b4fc;\n  --surface-paper: #000000;\n}"), "{theme}");
    assert!(inline.contains("--color-surface-paper: var(--surface-paper);") && inline.contains("--radius-card: var(--radius-card);"), "{inline}");
    // The step of Tailwind's own scale is not the design's to change.
    assert!(!theme.contains("  --spacing:") && !inline.contains("--spacing-16:"), "{theme}");
}

#[test]
fn tailwind_says_on_its_own_what_a_copy_changes() {
    let script = format!("{NESTED} set @8/Price fontSize=40 lineHeight=44px; set @8/Chip/Word fontSize=18");
    let generated = generate_script(&script, &["Screen"], Language::Tailwind);
    let screen = read(&generated, "Screen.tsx");
    let card = "className=\"gap-0.5! self-stretch p-5! w-auto! **:data-[part=card-price]:text-[40px] **:data-[part=card-price]:leading-11 **:data-[part=card-chip]:**:data-[part=chip-word]:text-[18px]\"";
    let sorted = |list: &str| list.split(['"', ' ']).map(str::to_owned).collect::<BTreeSet<_>>();
    let line = screen.lines().find(|line| line.contains("card-price")).unwrap();
    assert_eq!(sorted(line.trim()), sorted(card), "{screen}");
    assert!(screen.contains("<Card />"));
    assert!(read(&generated, "Card.tsx").contains(" data-part=\"card-price\""));
    assert!(!generated.files.iter().any(|file| file.path.ends_with(".module.css") || file.path.ends_with(".d.ts")));
}

#[test]
fn tailwind_writes_variants_and_states_as_static_classes() {
    let generated = generate_all("gold-preview.fig", Language::Tailwind);
    let button = read(&generated, "Button.tsx");
    for class in ["group/button ", "group-data-[style=ghost]/button:bg-transparent", "group-hover/button:", "group-focus-visible/button:", "group-data-disabled/button:opacity-50", "**:data-[part=button2-placeholder]:text-"] {
        assert!(button.contains(class), "no {class}");
    }
    assert!(read(&generated, "Lists.tsx").contains(" hover:"));
    for file in generated.files.iter().filter(|file| file.path.ends_with(".tsx")) {
        let text = String::from_utf8_lossy(&file.contents);
        assert!(!text.contains("styles.") && !text.contains("unset") && !text.contains("className=\"\""), "{}", file.path);
    }
}

/// A white box on a gray board, with what `keys` say.
fn boxed(keys: &str, language: Language) -> Generated {
    let script = format!("new frame \"Board\" in \"Page 1\" w=240 h=200 fill=#F4F4F5; new frame \"Box\" in @1 x=40 y=40 w=160 h=100 {} {keys}", if keys.starts_with("fill=") { "" } else { "fill=#FFFFFF" });
    generate_script(&script, &["Board"], language)
}

fn board(keys: &str) -> String {
    read(&boxed(keys, Language::React), "Board.module.css").to_owned()
}

#[test]
fn gradients_have_the_length_the_center_and_the_angle_they_are_drawn_with() {
    for (fill, css) in [
        ("linear 135 #111111 #222222", "linear-gradient(135deg, #111111 0%, #222222 100%)"),
        ("linear 33 #111111 20% #222222", "linear-gradient(33deg, #111111 20%, #222222 100%)"),
        ("radial #111111 #222222", "radial-gradient(closest-side, #111111 0%, #222222 100%)"),
        ("radial circle at 70% 60% #111111 #222222", "radial-gradient(circle "),
        ("conic #111111 #222222", "conic-gradient(#111111 0%, #222222 100%)"),
        ("conic from 45 at 30% 70% #111111 #222222", "conic-gradient(from 45deg at 30% 70%, "),
        ("#333333 + linear 90 #111111 #222222 multiply", "background-blend-mode: multiply, normal;"),
    ] {
        let sheet = board(&format!("fill=\"{fill}\""));
        assert!(rule(&sheet, ".box").contains(css), "{fill}: {sheet}");
    }
    let diamond = board("fill=\"diamond #111111 #222222\"");
    assert_eq!(rule(&diamond, ".box").matches("50% 50% no-repeat").count(), 4, "{diamond}");
}

#[test]
fn a_gradient_goes_through_letters_and_round_a_box_without_losing_its_corners() {
    let text = generate_script("new frame \"Board\" in \"Page 1\"; new text \"Title\" in @1 text=Hey fontSize=40 fill=\"linear 90 #111111 #222222\"", &["Board"], Language::Tailwind);
    let text = read(&text, "Board.tsx");
    assert!(text.contains("bg-clip-text") && text.contains("text-transparent"), "{text}");
    // A `g` hangs out of a line as tall as its letters: the background goes as far, and takes no room.
    let tight = generate_script("new frame \"Board\" in \"Page 1\"; new text \"Box\" in @1 text=Hogy fontSize=40 lineHeight=1 fill=\"linear 90 #111111 #222222\"", &["Board"], Language::React);
    let tight = read(&tight, "Board.module.css");
    assert!(rule(tight, ".box").contains("padding: 6px 0;") && rule(tight, ".box").contains("margin-top: -6px;") && rule(tight, ".box").contains("margin-bottom: -6px;"), "{tight}");
    let ring = board("radius=24 stroke=\"linear 135 #111111 #222222\" strokeWidth=6");
    let after = rule(&ring, ".box::after");
    assert!(after.contains("padding: 6px;") && after.contains("border-radius: inherit;") && after.contains("mask: ") && rule(&ring, ".box").contains("position: relative;"), "{ring}");
    assert!(rule(&board("blend=multiply"), ".box").contains("mix-blend-mode: multiply;"));
}

#[test]
fn a_hover_a_press_and_a_loop_of_one_layer_do_not_cancel_each_other() {
    let sheet = board("hover=\"y=-10 rotate=6 200ms\" press=\"scale=0.9 fill=#DC2626 100ms\" loop=\"x=20 1s alternate\"");
    let rest = rule(&sheet, ".box");
    assert!(rest.contains("transition-property: translate, rotate, scale, background-color;") && rest.contains("transition-duration: 200ms, 200ms, 100ms, 100ms;"), "{sheet}");
    assert!(rest.contains("animation: drift 1s cubic-bezier(0.4, 0, 0.2, 1) infinite alternate;"), "{sheet}");
    // A browser has no transition for what an animation holds, so the loop has a property of its own.
    assert!(sheet.contains("@keyframes drift {\n  to {\n    transform: translate(20px, 0);\n  }\n}"), "{sheet}");
    assert!(rule(&sheet, ".box:hover").contains("translate: 0 -10px;") && !rule(&sheet, ".box:hover").contains("scale"));
    // A press is over a hover, and keeps what that does.
    let press = rule(&sheet, ".box:active");
    assert!(press.contains("translate: 0 -10px;") && press.contains("scale: 0.9;") && press.contains("background: #dc2626;"), "{sheet}");
    assert!(sheet.contains("@media (prefers-reduced-motion: reduce) {\n  .box {\n    animation: none;\n    transition: none;\n  }\n}"), "{sheet}");
    assert!(!sheet.contains(": all"));
}

#[test]
fn an_enter_waits_as_it_comes_in_and_adds_up_with_a_loop() {
    let sheet = board("enter=\"opacity=0 y=60 1s linear delay=100ms\" loop=\"y=-20 1s linear\"");
    let rest = rule(&sheet, ".box");
    assert!(rest.contains("animation: rise 1s linear 100ms backwards, float 1s linear infinite;") && rest.contains("animation-composition: replace, add;"), "{sheet}");
    assert!(sheet.contains("@keyframes rise {\n  from {\n    opacity: 0;\n    translate: 0 60px;\n  }\n}"), "{sheet}");
    let rows = "new frame \"Board\" in \"Page 1\" w=200 h=200 layout=column gap=8 enter=\"opacity=0 400ms stagger=60ms\"; new rect \"One\" in @1 w=40 h=20; new rect \"Two\" in @1 w=40 h=20; new rect \"Three\" in @1 w=40 h=20";
    let rows = generate_script(rows, &["Board"], Language::React);
    let rows = read(&rows, "Board.module.css");
    assert!(!rule(rows, ".root").contains("animation") && !rule(rows, ".one").contains("60ms"), "{rows}");
    assert!(rule(rows, ".two").contains(" 60ms backwards;") && rule(rows, ".three").contains(" 120ms backwards;"), "{rows}");
    assert_eq!(rows.matches("@keyframes").count(), 1);
}

const LIFTED: &str = "token \"Accent\" #7C3AED Dark=#22D3EE; new frame \"Card\" in \"Page 1\" w=160 h=100 fill=#FFFFFF radius=12 clip=true hover=\"y=-10 shadow=0_10_20_#00000044 200ms\"; \
    new rect \"Dot\" in @1 x=16 y=16 w=24 h=24 fill=#7C3AED hover=\"x=60 fill=$Accent 200ms group\"; new rect \"Self\" in @1 x=16 y=60 w=24 h=24 fill=#0EA5E9 hover=\"scale=1.4 200ms\"; component @1; \
    new frame \"Panel\" in \"Page 1\" w=200 h=140; use Card in @4 x=20 y=20 name=Inner; component @4; ";

#[test]
fn a_group_goes_with_the_component_and_a_token_stays_one() {
    let script = format!("{LIFTED}new frame \"Board\" in \"Page 1\" w=240 h=200; use Card in @6 x=20 y=20 name=Use");
    let generated = generate_script(&script, &["Board"], Language::React);
    let card = read(&generated, "Card.module.css");
    assert!(rule(card, ".root:hover .dot").contains("background: var(--accent);") && rule(card, ".self:hover").contains("scale: 1.4;"), "{card}");
    // The shadow is there all along, unseen, so that it fades and does not grow.
    assert!(rule(card, ".root").contains("box-shadow: 0 10px 20px transparent;") && rule(card, ".root:hover").contains("box-shadow: 0 10px 20px #00000044;"), "{card}");
    let tailwind = generate_script(&script, &["Board"], Language::Tailwind);
    let card = read(&tailwind, "Card.tsx");
    for class in ["group/card ", "group-hover/card:translate-x-15", "group-hover/card:bg-accent", "hover:-translate-y-2.5", "hover:scale-140", "transition-[translate,box-shadow]", "duration-200", "ease-in-out", "motion-reduce:transition-none"] {
        assert!(card.contains(class), "no {class} in {card}");
    }
}

#[test]
fn a_copy_takes_back_or_changes_what_its_component_does() {
    let script = format!("{LIFTED}new frame \"Board\" in \"Page 1\" w=240 h=200; use Card in @6 x=20 y=20 name=Use hover=none; set @7/Dot fill=#16A34A; set @7/Self hover=\"rotate=9 200ms\"");
    let sheet = generate_script(&script, &["Board"], Language::React);
    let sheet = read(&sheet, "Board.module.css");
    assert!(rule(sheet, ".use:hover").contains("translate: none;") && rule(sheet, ".use:hover").contains("box-shadow: none;"), "{sheet}");
    assert!(rule(sheet, "\n.use").contains("transition-property: none;"), "{sheet}");
    // Its own fill at rest is as strong as the hover of the component, which is said again.
    assert!(rule(sheet, ".use:hover [data-part=\"card-dot\"]").contains("background: var(--accent);"), "{sheet}");
    assert!(rule(sheet, ".use [data-part=\"card-self\"]:hover").contains("rotate: 9deg;") && rule(sheet, ".use [data-part=\"card-self\"]:hover").contains("scale: none;"), "{sheet}");
    let tailwind = generate_script(&script, &["Board"], Language::Tailwind);
    let tailwind = read(&tailwind, "Board.tsx");
    for class in ["hover:translate-y-0!", "hover:shadow-none!", "hover:**:data-[part=card-dot]:bg-accent", "**:data-[part=card-self]:hover:rotate-9"] {
        assert!(tailwind.contains(class), "no {class} in {tailwind}");
    }
}

#[test]
fn a_group_in_a_nested_copy_goes_with_the_copy_it_is_in() {
    let script = format!("{LIFTED}new frame \"Board\" in \"Page 1\" w=240 h=200; use Panel in @6 x=20 y=20 name=Use; set @7/Inner/Dot hover=\"x=90 200ms group\"");
    let sheet = generate_script(&script, &["Board"], Language::React);
    let sheet = read(&sheet, "Board.module.css");
    assert!(rule(sheet, ".use [data-part=\"panel-inner\"]:hover [data-part=\"card-dot\"]").contains("translate: 90px 0;"), "{sheet}");
    let tailwind = generate_script(&script, &["Board"], Language::Tailwind);
    assert!(read(&tailwind, "Board.tsx").contains("**:data-[part=panel-inner]:hover:**:data-[part=card-dot]:translate-x-22.5"), "{}", read(&tailwind, "Board.tsx"));
}

#[test]
fn a_turned_or_mirrored_layer_moves_within_its_turn() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/gold-preview.fig");
    let mut file = FigFile::open_to_edit(&path).unwrap();
    crate::edit::run(&mut file, "set 1:1575 hover=\"x=14 y=6 rotate=20 200ms\"; set 1:1576 hover=\"rotate=20 scale=1.5 200ms\"").unwrap();
    let catalog = components::list(&file).unwrap();
    let targets = crate::select::records(&crate::select::Outline::new(&file), "1:1546");
    let generated = generate(&file, &catalog, &targets, Language::React).unwrap();
    let sheet = read(&generated, "Tooltip.module.css");
    // Turned a quarter, what goes right for it goes down for the page.
    assert!(rule(sheet, ".rightBeak").contains("rotate: 90deg;") && !rule(sheet, ".rightBeak").contains("transform"), "{sheet}");
    assert!(rule(sheet, ".rightBeak:hover").contains("translate: -6px 14px;\n  rotate: 110deg;"), "{sheet}");
    // In a mirror a turn goes the other way.
    assert!(rule(sheet, ".bottomBeak").contains("scale: 1 -1;") && rule(sheet, ".bottomBeak:hover").contains("rotate: -20deg;\n  scale: 1.5 -1.5;"), "{sheet}");
}

#[test]
fn the_hover_drawn_as_a_variant_works_beside_the_one_said() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/gold-preview.fig");
    let mut file = FigFile::open_to_edit(&path).unwrap();
    let catalog = components::list(&file).unwrap();
    let lists = catalog.iter().find(|component| component.name == "Lists").unwrap();
    let rest = lists.variants.iter().find(|variant| variant.values[0] == "Default").unwrap();
    crate::edit::run(&mut file, &format!("set {} hover=\"y=-4 stroke=#DC2626 200ms\"", crate::select::id(rest.guid))).unwrap();
    let generated = generate(&file, &catalog, &[lists.record], Language::React).unwrap();
    let sheet = read(&generated, "Lists.module.css");
    let hovers: Vec<&str> = sheet.split("\n}\n").filter(|block| block.contains(":hover")).collect();
    assert!(hovers.len() > 1 && hovers.last().unwrap().contains("translate: 0 -4px;"), "{sheet}");
    assert!(!sheet.contains("translate: none") && !sheet.contains("transition-property: none"), "{sheet}");
}

#[test]
fn what_leans_or_leaves_the_plane_is_seen_from_where_the_viewer_sees_it() {
    let tilted = boxed("hover=\"tilt=12 200ms\"", Language::React);
    let sheet = read(&tilted, "Board.module.css");
    assert!(rule(sheet, ".box").contains("transform: perspective(500px);") && rule(sheet, ".box:hover").contains("rotateY(calc(var(--tilt-x, 0) * 12deg))"), "{sheet}");
    assert!(read(&tilted, "Board.tsx").contains("onPointerMove={tilt}") && read(&tilted, "tilt.ts").contains("\nexport function tilt("));
    let page = boxed("hover=\"tilt=12 200ms\"", Language::Html);
    assert!(read(&page, "Board.html").contains(" data-tilt") && read(&page, "Board.html").contains("addEventListener('pointermove', tilt)"));
}

#[test]
fn a_fill_that_cannot_mix_fades_in_under_what_the_layer_holds() {
    let sheet = board("hover=\"fill=linear_90_#111111_#222222 200ms\"");
    let before = rule(&sheet, ".box::before");
    assert!(before.contains("opacity: 0;") && before.contains("z-index: -1;") && before.contains("transition: opacity 200ms ") && rule(&sheet, ".box").contains("isolation: isolate;"), "{sheet}");
    assert!(rule(&sheet, ".box:hover::before").contains("opacity: 1;"), "{sheet}");
}

#[test]
fn shaders_share_one_module_that_only_designs_with_one_have() {
    let two = "new frame \"Board\" in \"Page 1\" w=240 h=200; new rect \"One\" in @1 w=100 h=100 radius=16 shader=\"plasma #7C3AED\"; new rect \"Two\" in @1 x=120 w=100 h=100 shader=\"waves speed=0.5\"";
    let react = generate_script(two, &["Board"], Language::React);
    let (module, board) = (read(&react, "shader.ts"), read(&react, "Board.tsx"));
    assert!(board.contains("import { Shader, plasma, waves } from './shader'") && board.contains("colors={['#7c3aed']}") && board.contains("speed={0.5}"), "{board}");
    assert_eq!(module.matches("getContext('webgl2'").count(), 1);
    // Nothing is left of the notes that its types are, and nothing is lent that no program calls.
    assert!(!module.contains("/*:") && !module.contains("/*as") && !module.contains("sdBox"), "{module}");
    let page = generate_script(two, &["Board"], Language::Html);
    let page = read(&page, "Board.html");
    assert!(page.contains("<canvas") && page.contains("const programs = { plasma, waves }") && !page.contains(": string"), "{page}");
    for language in [Language::React, Language::Tailwind, Language::Html] {
        assert!(!boxed("radius=8", language).files.iter().any(|file| file.path == "shader.ts" || file.path == "tilt.ts" || String::from_utf8_lossy(&file.contents).contains("<script")));
    }
}

#[test]
fn a_shader_over_the_pixels_of_a_layer_is_a_note_and_one_over_what_is_behind_a_blur() {
    let filter = boxed("shader=chromatic", Language::React);
    let code = read(&filter, "Board.tsx");
    assert!(code.contains("/* Box: its shader (chromatic) works on the pixels") && filter.notes.len() == 1 && !filter.files.iter().any(|file| file.path == "shader.ts"), "{code}");
    let frost = boxed("shader=frost", Language::React);
    assert!(read(&frost, "Board.tsx").contains("/* Box: its shader (frost) bends") && rule(read(&frost, "Board.module.css"), ".box").contains("backdrop-filter: blur("));
    // A square below 0 is a square in the browser too.
    assert!(read(&boxed("shader=aurora", Language::React), "shader.ts").contains("#define pow pow_"));
    // A name cannot end the comment it is in.
    let named = generate_script("new frame \"a --> b */\" in \"Page 1\" w=90 h=90 shader=chromatic", &["a --> b */"], Language::Html);
    let page = named.files.iter().find(|file| file.path.ends_with(".html")).map(|file| String::from_utf8_lossy(&file.contents).into_owned()).unwrap();
    assert!(page.contains("<!-- a - -> b */: its shader"), "{page}");
    assert!(boxed("shader=aurora", Language::Html).notes.is_empty());
}

/// A race with a canvas in it, a button that is one, and a card that holds both.
const PAINTED: &str = "token hot #C8FF00; token cold #334155
    new frame Race in \"Page 1\" w=200 h=60 fill=#111111; new rect Lane in Race x=10 y=10 w=100 h=20 radius=4 shader=\"plasma $hot scale=5\"; new rect Bare in Race x=10 y=35 w=100 h=20 fill=#222222; component Race
    new frame Knob in \"Page 1\" y=200 w=40 h=40 shader=\"waves $hot\"; component Knob
    new frame Card in \"Page 1\" y=400 w=300 h=200; use Race in Card x=10 y=10; use Knob in Card x=10 y=100; component Card
    new frame Board in \"Page 1\" x=600 w=900 h=900;";

/// What each canvas of a page shows, in order.
fn canvases(page: &str) -> Vec<String> {
    page.split("data-shader=\"").skip(1).map(|rest| rest.split_once('"').unwrap().0.replace("&quot;", "\"")).collect()
}

#[test]
fn a_copy_changes_the_numbers_the_colors_or_the_program_of_a_shader() {
    let script = format!(
        "{PAINTED} use Race in Board name=Same; use Race in Board y=100 name=Numbers; use Race in Board y=200 name=Colors; use Race in Board y=300 name=Program; use Knob in Board y=400 name=Own
        set Numbers/Lane shader=\"plasma $hot scale=9\"; set Colors/Lane shader=\"plasma $cold scale=5\"; set Program/Lane shader=\"waves $cold speed=0.5\"; set Own shader=\"waves $cold\""
    );
    let html = generate_script(&script, &["Board"], Language::Html);
    let page = read(&html, "Board.html");
    let plasma = |color: &str, scale: u32| format!("{{\"program\":\"plasma\",\"colors\":[\"var(--{color})\"],\"numbers\":{{\"scale\":{scale}}}}}");
    let expected = [
        plasma("hot", 5),
        plasma("hot", 9),
        plasma("cold", 5),
        "{\"program\":\"waves\",\"colors\":[\"var(--cold)\"],\"speed\":0.5}".into(),
        "{\"program\":\"waves\",\"colors\":[\"var(--cold)\"]}".into(),
    ];
    assert_eq!(canvases(page), expected, "{page}");
    assert!(page.contains("const programs = { plasma, waves }") && html.notes.is_empty(), "{:?}", html.notes);
    for language in [Language::React, Language::Tailwind] {
        let code = generate_script(&script, &["Board"], language);
        let (board, race, knob) = (read(&code, "Board.tsx"), read(&code, "Race.tsx"), read(&code, "Knob.tsx"));
        for said in [
            "laneShader={{ program: plasma, colors: ['var(--hot)'], numbers: { scale: 9 } }}",
            "laneShader={{ program: plasma, colors: ['var(--cold)'], numbers: { scale: 5 } }}",
            "laneShader={{ program: waves, colors: ['var(--cold)'], speed: 0.5 }}",
            "shader={{ program: waves, colors: ['var(--cold)'] }}",
            "import { plasma, waves } from './shader'",
        ] {
            assert!(board.contains(said), "no {said} in {board}");
        }
        // The copy that changes nothing says nothing.
        assert_eq!(board.matches("laneShader=").count(), 3, "{board}");
        assert!(race.contains("laneShader?: Look | false") && race.contains("{laneShader !== false && (") && race.contains("{...(laneShader ?? { program: plasma, colors: ['var(--hot)'], numbers: { scale: 5 } })}"), "{race}");
        assert!(race.contains("import { Shader, plasma, type Look } from './shader'") && knob.contains("shader?: Look | false"), "{race}{knob}");
    }
}

#[test]
fn a_copy_changes_a_shader_through_the_copies_around_it() {
    let script = format!("{PAINTED} use Card in Board name=First; use Card in Board y=300 name=Second; set Card/Race/Lane shader=\"plasma $hot scale=7\"; set Second/Race/Lane shader=\"plasma $cold scale=8\"; set Second/Knob shader=\"waves $cold\"");
    let html = generate_script(&script, &["Board"], Language::Html);
    let shown = canvases(read(&html, "Board.html"));
    let says = |at: usize, words: [&str; 2]| words.iter().all(|word| shown[at].contains(word));
    assert!(shown.len() == 4 && says(0, ["hot", "\"scale\":7"]) && says(1, ["waves", "hot"]) && says(2, ["cold", "\"scale\":8"]) && says(3, ["waves", "cold"]), "{shown:?}");
    let react = generate_script(&script, &["Board"], Language::React);
    let card = read(&react, "Card.tsx");
    assert!(card.contains("laneShader={laneShader ?? { program: plasma, colors: ['var(--hot)'], numbers: { scale: 7 } }}") && card.contains("shader={knobShader}"), "{card}");
}

#[test]
fn a_copy_gives_a_shader_to_a_plain_layer_or_takes_one_away() {
    let script = format!("{PAINTED} use Race in Board name=Same; use Race in Board y=100 name=Given; use Race in Board y=200 name=Taken; set Given/Bare shader=\"waves $cold\"; set Taken/Lane shader=none fill=#FF0000");
    let html = generate_script(&script, &["Board"], Language::Html);
    let shown = canvases(read(&html, "Board.html"));
    let programs: Vec<bool> = shown.iter().map(|look| look.contains("waves")).collect();
    assert_eq!(programs, [false, false, true], "{shown:?}");
    assert!(rule(read(&html, "Board.css"), "[data-part=\"race-lane\"]").contains("background: #ff0000;") && html.notes.is_empty(), "{:?}", html.notes);
    let react = generate_script(&script, &["Board"], Language::React);
    let (board, race) = (read(&react, "Board.tsx"), read(&react, "Race.tsx"));
    assert!(board.contains("bareShader={{ program: waves, colors: ['var(--cold)'] }}") && board.contains("laneShader={false}"), "{board}");
    assert!(race.contains("{bareShader && (") && race.contains("{...bareShader}"), "{race}");
}

#[test]
fn what_no_page_can_do_of_the_shader_of_a_copy_is_told() {
    let copies = "use Race in Board name=Same; use Race in Board y=100 name=Other;";
    let quiet = generate_script(&format!("{PAINTED} {copies}"), &["Board"], Language::Html);
    assert!(quiet.notes.is_empty(), "{:?}", quiet.notes);
    for (change, note) in [
        ("set Other/Lane shader=frost", "Lane: its shader (frost) bends"),
        ("set Other/Lane shader=chromatic", "Lane: its shader (chromatic) works"),
    ] {
        for language in [Language::React, Language::Tailwind, Language::Html] {
            let told = generate_script(&format!("{PAINTED} {copies} {change}"), &["Board"], language).notes;
            assert!(told.len() == 1 && told.iter().all(|told| told.starts_with(note)), "{change}: {told:?}");
        }
    }
    let pill = "new frame Pill in \"Page 1\" layout=row padding=10 w=100 h=40 stroke=#FFFFFF strokeWidth=1 shader=plasma; component Pill; new frame Board in \"Page 1\" x=300 w=200 h=200; use Pill in Board name=Other; set Other strokeWidth=4";
    let told = generate_script(pill, &["Board"], Language::Html).notes;
    assert!(told.iter().any(|note| note.starts_with("Other: a copy changes its border")), "{told:?}");
}

#[test]
fn a_shader_that_a_copy_gives_to_a_drawing_or_a_picture_is_told() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/gold-preview.fig");
    let photo = std::env::temp_dir().join(format!("fastpencil-code-{}.gif", std::process::id()));
    std::fs::write(&photo, b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;").unwrap();
    let mut file = FigFile::open_to_edit(&path).unwrap();
    let script = format!("new page Marks; new frame Star in Marks w=200 h=60; mv 1:3500 in Star; new image Photo in Star y=60 w=20 h=20 src=\"{}\"; new text Word in Star y=90 text=Hi; component Star; new frame Board in Marks x=300 w=200 h=200; use Star in Board name=Other; set Other/preline shader=plasma; set Other/Photo shader=waves", photo.display());
    crate::edit::run(&mut file, &script).unwrap();
    std::fs::remove_file(&photo).unwrap();
    let catalog = components::list(&file).unwrap();
    let targets = crate::select::records(&crate::select::Outline::new(&file), "Marks/Board");
    for language in [Language::React, Language::Tailwind, Language::Html] {
        let told = generate(&file, &catalog, &targets, language).unwrap();
        for note in ["preline: its shader (plasma) fills a drawing", "Photo: a copy of Star gives it a shader (waves)"] {
            assert!(told.notes.iter().any(|told| told.starts_with(note)), "no {note} in {:?}", told.notes);
        }
        // No prop is offered that would do nothing.
        assert!(told.files.iter().all(|file| !String::from_utf8_lossy(&file.contents).contains("Shader?: ")));
    }
}

#[test]
fn a_copy_in_a_slot_of_a_copy_keeps_what_it_changes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/slots.fig");
    let mut file = FigFile::open_to_edit(&path).unwrap();
    crate::edit::run(&mut file, "new frame Host in \"Slots fixture\" x=3000 w=700 h=300; mv 14:82 in Host; set 14:23 shader=plasma; set 14:82/14:91 shader=waves; set 14:82/14:91/14:24 text=Changed").unwrap();
    let catalog = components::list(&file).unwrap();
    let targets = crate::select::records(&crate::select::Outline::new(&file), "Host");
    let html = generate(&file, &catalog, &targets, Language::Html).unwrap();
    let page = read(&html, "Host.html");
    let shown = canvases(page);
    assert!(shown.len() == 2 && shown[0].contains("plasma") && shown[1].contains("waves"), "{shown:?}");
    assert!(page.contains(">Changed<"), "{page}");
}
