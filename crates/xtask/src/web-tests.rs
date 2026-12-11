use super::{foreign_imports, layers, own_imports, registrations, ts_files};
use crate::fixture::Fixture;

const LOCAL: &str = "import { registerScreen } from \"../../core/registry.ts\";\nimport { draw } from \"./draw.ts\";\n\
                     registerScreen({ hash: \"#/local\", title: \"Local\", modes: [\"browser\", \"panel\"], render: draw });\n";
const PILLS: &str = "import { registerPart } from \"../../core/registry.ts\";\nregisterPart({ slot: \"titlebar.right\", modes: [\"browser\"], mount() {} });\n";

/// A small page that keeps every rule.
fn good_page(fixture: &Fixture) -> &Fixture {
    fixture
        .write(
            "web/package.json",
            "{\"dependencies\":{\"marked\":\"1.0.0\"},\"devDependencies\":{\"@playwright/test\":\"1.0.0\"}}",
        )
        .write("web/src/main.ts", "import { start } from \"./core/index.ts\";\nstart();\n")
        .write(
            "web/src/core/index.ts",
            "import \"./core.css\";\nexport function start(): void {}\n",
        )
        .write(
            "web/src/core/registry.ts",
            "export function registerScreen(screen: object): void {}\nexport function registerPart(part: object): void {}\n",
        )
        .write("web/src/screens/local/register.ts", LOCAL)
        .write("web/src/screens/local/draw.ts", "import { x } from \"../../core/index.ts\";\nexport function draw() {}\n")
        .write("web/src/parts/pills/register.ts", PILLS)
        .write("web/tests/a.spec.ts", "import { test } from \"./harness/fixtures.ts\";\n")
        // A browser test may call the registries to check them.
        .write(
            "web/tests/registry.spec.ts",
            "import { registerScreen } from \"../src/core/registry.ts\";\nregisterScreen({ hash: \"#/local\" });\nregisterScreen({ hash: h });\n",
        )
        .write("web/node_modules/x/index.ts", "import \"../../src/screens/local/draw.ts\";\n")
        .write("web/dist/app.ts", "import \"../src/parts/pills/register.ts\";\n")
}

fn run(fixture: &Fixture) -> Vec<String> {
    let root = fixture.root();
    let web = root.join("web");
    let files = ts_files(&web).unwrap();
    let mut problems = own_imports(root, &web, &files);
    problems.extend(registrations(root, &web, &files));
    problems.extend(layers(root, &web, &files));
    problems.extend(foreign_imports(root, &web, &files));
    problems
}

#[test]
fn a_page_that_keeps_every_rule_passes() {
    let fixture = Fixture::new("web-good");
    good_page(&fixture);
    assert_eq!(run(&fixture), Vec::<String>::new());
}

#[test]
fn importing_a_screen_or_part_from_outside_its_folder_fails() {
    let fixture = Fixture::new("web-imports");
    good_page(&fixture)
        .write("web/src/main.ts", "import \"./screens/local/register.ts\";\nimport { start } from \"./core/index.ts\";\n")
        .write("web/src/core/frame.ts", "export { draw } from \"../screens/local\";\nconst p = import(\"../parts/pills/register.ts\");\n")
        .write("web/src/parts/pills/use.ts", "import { draw } from \"../../screens/local/draw.ts\";\n")
        .write("web/tests/b.spec.ts", "import \"../src/parts/pills/register.ts\";\n");
    let found = run(&fixture);
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(
        found[0].starts_with(
            "web/src/core/frame.ts:1: imports \"../screens/local\" from web/src/screens/local"
        ),
        "{found:?}"
    );
    assert!(
        found[1].starts_with("web/src/core/frame.ts:2:"),
        "{found:?}"
    );
    assert!(found[2].starts_with("web/src/main.ts:1:"), "{found:?}");
    assert!(
        found[3].starts_with("web/src/parts/pills/use.ts:1:"),
        "{found:?}"
    );
    assert!(found[4].starts_with("web/tests/b.spec.ts:1:"), "{found:?}");
}

#[test]
fn a_duplicate_screen_hash_fails() {
    let fixture = Fixture::new("web-duplicate-hash");
    good_page(&fixture).write(
        "web/src/screens/other/register.ts",
        "import { registerScreen } from \"../../core/registry.ts\";\nregisterScreen({ hash: '#/local', title: \"Other\" });\n",
    );
    let found = run(&fixture);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0],
        "the screen hash \"#/local\" is signed up more than once: web/src/screens/local/register.ts:3, web/src/screens/other/register.ts:2"
    );
}

#[test]
fn signing_up_outside_a_register_file_or_without_a_plain_hash_fails() {
    let fixture = Fixture::new("web-sign-up");
    good_page(&fixture)
        .write(
            "web/src/screens/local/more.ts",
            "registerScreen({ hash: \"#/more\" });\n",
        )
        .write(
            "web/src/core/frame.ts",
            "registerPart({ slot: \"screen.top\" });\n",
        )
        .write(
            "web/src/parts/pills/register.ts",
            "registerScreen({ hash: \"#/pills\" });\n",
        )
        .write(
            "web/src/screens/odd/register.ts",
            "const h = \"#/odd\";\nregisterScreen({ hash: h });\n",
        );
    let found = run(&fixture);
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(
        found[0].starts_with("web/src/core/frame.ts:1: registerPart(…) is called outside"),
        "{found:?}"
    );
    assert!(
        found[1]
            .starts_with("web/src/parts/pills/register.ts:1: registerScreen(…) is called outside"),
        "{found:?}"
    );
    assert!(
        found[2]
            .starts_with("web/src/screens/local/more.ts:1: registerScreen(…) is called outside"),
        "{found:?}"
    );
    assert!(
        found[3].starts_with(
            "web/src/screens/odd/register.ts:2: the screen's `hash` must be a plain string"
        ),
        "{found:?}"
    );
}

#[test]
fn script_files_other_than_typescript_fail() {
    let fixture = Fixture::new("web-other-scripts");
    good_page(&fixture)
        .write("web/src/core/old.mjs", "export const a = 1;\n")
        .write("web/src/screens/local/view.tsx", "export const b = 1;\n")
        .write("web/tests/helper.js", "module.exports = 1;\n")
        .write("web/node_modules/x/index.js", "module.exports = 1;\n")
        .write("web/dist/app.js", "(() => {})();\n");
    let root = fixture.root();
    let found = super::only_typescript(root, &root.join("web")).unwrap();
    assert_eq!(
        found,
        [
            "web/src/core/old.mjs is not TypeScript: the page's scripts are .ts files only (R-91)",
            "web/src/screens/local/view.tsx is not TypeScript: the page's scripts are .ts files only (R-91)",
            "web/tests/helper.js is not TypeScript: the page's scripts are .ts files only (R-91)",
        ]
    );
}

#[test]
fn a_sign_up_function_imported_under_another_name_fails() {
    let fixture = Fixture::new("web-aliased-sign-up");
    good_page(&fixture)
        .write(
            "web/src/screens/local/register.ts",
            "import { registerScreen as add } from \"../../core/registry.ts\";\nadd({ hash: \"#/local\" });\n",
        )
        .write(
            "web/src/core/frame.ts",
            "export { registerPart as part } from \"./registry.ts\";\n",
        );
    let found = run(&fixture);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].starts_with("web/src/core/frame.ts:1: registerPart is renamed"),
        "{found:?}"
    );
    assert!(
        found[1].starts_with("web/src/screens/local/register.ts:1: registerScreen is renamed"),
        "{found:?}"
    );
}

#[test]
fn core_using_services_fails_and_the_other_directions_pass() {
    let fixture = Fixture::new("web-layers");
    good_page(&fixture)
        .write(
            "web/src/services/models.ts",
            "import { x } from \"../core/index.ts\";\nexport const m = 1;\n",
        )
        .write(
            "web/src/services/loads.ts",
            "import { m } from \"./models.ts\";\n",
        )
        .write(
            "web/src/screens/local/use.ts",
            "import { m } from \"../../services/models.ts\";\n",
        )
        .write(
            "web/src/parts/pills/use.ts",
            "import type { M } from \"../../services/models.ts\";\n",
        )
        .write(
            "web/tests/models.test.ts",
            "import { m } from \"../src/services/models.ts\";\n",
        )
        .write(
            "web/src/core/bad.ts",
            "import { m } from \"../services/models.ts\";\nexport type { M } from \"../services/models.ts\";\nconst l = import(\"../services/loads.ts\");\n",
        );
    let found = run(&fixture);
    assert_eq!(found.len(), 3, "{found:?}");
    for (problem, line) in found.iter().zip([1, 2, 3]) {
        assert!(
            problem.starts_with(&format!(
                "web/src/core/bad.ts:{line}: imports \"../services/"
            )),
            "{found:?}"
        );
        assert!(
            problem.contains("imports go one way: core, then services, then screens and parts"),
            "{found:?}"
        );
    }
}

#[test]
fn generated_types_import_only_each_other() {
    let fixture = Fixture::new("web-types");
    good_page(&fixture)
        .write(
            "web/src/types/api.ts",
            "export interface A { a: string; }\nexport * from \"./operations.ts\";\n",
        )
        .write(
            "web/src/types/operations.ts",
            "import type { A } from \"./api.ts\";\nexport type GetAAnswer = A;\n",
        )
        .write(
            "web/src/types/bad.ts",
            "import { m } from \"../services/models.ts\";\n",
        );
    let found = run(&fixture);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("web/src/types/bad.ts:1: imports \"../services/models.ts\""),
        "{found:?}"
    );
}

#[test]
fn an_import_that_is_not_relative_a_listed_package_or_node_fails_in_every_form() {
    let fixture = Fixture::new("web-foreign");
    good_page(&fixture)
        .write(
            "web/src/services/ok.ts",
            "import { Marked } from \"marked\";
import type { T } from \"marked/lib/x\";
import { test } from \"node:test\";
export * from \"./ok2.ts\";
",
        )
        .write(
            "web/tests/ok.spec.ts",
            "import { test } from \"@playwright/test\";
import \"@playwright/test/reporter\";
",
        )
        .write(
            "web/src/core/bad.ts",
            "import type { A } from \"src/services/a.ts\";
             export { b } from \"@/services/b.ts\";
             import \"src/services/c.ts\";
             const d = import(\"/src/services/d.ts\");
             import {
  e,
  f,
} from \"@/services/e.ts\";
             import g from \"left-pad\";
             import h from \"markedx\";
",
        );
    let found = run(&fixture);
    assert_eq!(found.len(), 7, "{found:?}");
    let lines = [1, 2, 3, 4, 8, 9, 10];
    let names = [
        "src/services/a.ts",
        "@/services/b.ts",
        "src/services/c.ts",
        "/src/services/d.ts",
        "@/services/e.ts",
        "left-pad",
        "markedx",
    ];
    for ((problem, line), name) in found.iter().zip(lines).zip(names) {
        assert!(
            problem.starts_with(&format!("web/src/core/bad.ts:{line}: imports \"{name}\"")),
            "{found:?}"
        );
        assert!(problem.contains("only relative paths"), "{found:?}");
    }
}

/// What the loose-state check says about one page file's text.
fn loose(path: &str, text: &str) -> Vec<String> {
    let fixture = Fixture::new("web-loose");
    fixture.write(path, text);
    let root = fixture.root();
    let files = ts_files(&root.join("web")).unwrap();
    crate::web_loose::loose_state(root, &files)
}

#[test]
fn a_module_level_let_or_var_outside_services_fails_in_every_form() {
    let screen = "web/src/screens/local/draw.ts";
    for (text, name) in [
        ("let open = true;\n", "open"),
        ("let\topen = true;\n", "open"),
        ("declare let open: boolean;\n", "open"),
        ("export let open = 1;\n", "open"),
        ("var open = 1;\n", "open"),
        ("const a = 1; let open = 2;\n", "open"),
        ("{\n  let open = 1;\n}\n", "open"),
        (
            "if (a) {\n  let open = 1;\n} else {\n  var other = 2;\n}\n",
            "open",
        ),
        ("let a = 1, open = 2;\n", "open"),
        ("let a, open;\n", "open"),
        ("let { x, y: open } = z;\n", "open"),
        ("let [first, open = f(1, 2)] = z;\n", "open"),
        (
            "let a: Map<string, number> = new Map(), open = 1;\n",
            "open",
        ),
    ] {
        let found = loose(screen, text);
        assert!(
            found.iter().any(|p| p.contains(&format!("`{name}`"))),
            "{text:?}: {found:?}"
        );
    }
}

#[test]
fn a_let_that_is_not_module_level_or_not_code_passes() {
    let screen = "web/src/screens/local/draw.ts";
    for text in [
        "export function draw() {\n  let inner = 1;\n}\n",
        "const f = () => {\n  let inner = 1;\n};\n",
        "class A {\n  m() {\n    let inner = 1;\n  }\n}\n",
        "for (let i = 0; i < 3; i++) {}\n",
        "// let a = 1;\nconst s = \"let b = 2;\";\n/* var c = 3; */\n",
        "const o = { f() { let x = 1; } };\n",
        "let_it = 1;\nobj.let = 2;\n",
    ] {
        assert_eq!(loose(screen, text), Vec::<String>::new(), "{text:?}");
    }
    assert_eq!(
        loose("web/src/services/a.ts", "let kept = 1;\n"),
        Vec::<String>::new()
    );
    assert_eq!(
        loose("web/src/core/a.test.ts", "let t = 1;\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_kept_name_passes_once_in_its_own_file_only() {
    assert_eq!(
        loose("web/src/core/api.ts", "let state = 1;\nlet mode = 2;\n"),
        Vec::<String>::new()
    );
    let twice = loose(
        "web/src/core/api.ts",
        "let state = 1;\nlet state = 2;\nlet stranger = 3;\n",
    );
    assert_eq!(twice.len(), 2, "{twice:?}");
    assert!(
        twice
            .iter()
            .any(|p| p.contains("api.ts:2") && p.contains("declared again"))
    );
    assert!(
        twice
            .iter()
            .any(|p| p.contains("api.ts:3") && p.contains("stranger"))
    );
    let elsewhere = loose("web/src/core/other.ts", "let state = 1;\n");
    assert_eq!(elsewhere.len(), 1, "{elsewhere:?}");
}
