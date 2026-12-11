use crate::library::Library;
use crate::llama::models::Models;
use crate::llama::scratch::Scratch;
use crate::settings::LocalModel;
use std::fs;
fn entry(name: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: format!("C:/elsewhere/{name}.gguf"),
        ..LocalModel::default()
    }
}

#[test]
fn s9_1_s9_7_the_order_is_the_entries_then_the_last_list_read_without_reading_the_disk() {
    let scratch = Scratch::new("library-order");
    let models_dir = scratch.join("models");
    fs::create_dir_all(&models_dir).unwrap();
    fs::write(models_dir.join("b.gguf"), b"b").unwrap();
    fs::write(models_dir.join("a.gguf"), b"a").unwrap();
    let entries = vec![entry("z"), entry("y")];
    let library = Library::new(models_dir.clone(), entries, Models::new(Vec::new(), 0)).unwrap();
    // Before any look at the disk: the entries alone.
    assert_eq!(library.order(), ["z", "y"]);
    library.update_now();
    let a = models_dir.join("a.gguf").to_string_lossy().into_owned();
    let b = models_dir.join("b.gguf").to_string_lossy().into_owned();
    let found: Vec<String> = library
        .last_names()
        .into_iter()
        .filter(|name| name == &a || name == &b)
        .collect();
    assert_eq!(found.len(), 2, "{found:?}");
    let mut expected = vec!["z".to_owned(), "y".to_owned()];
    expected.extend(found);
    assert_eq!(library.order(), expected);
    // A file added since is not known until the library looks again
    // (decision 505); the entries follow an apply at once.
    fs::write(models_dir.join("c.gguf"), b"c").unwrap();
    library.set_local_models(vec![entry("y"), entry("x")]);
    let order = library.order();
    assert_eq!(order[..2], ["y", "x"]);
    assert_eq!(order.len(), 4, "{order:?}");
}

mod matcher {
    use super::super::{Forms, Matcher, Reached, missing};
    use crate::settings::Alias;

    const FILE_A: &str = "C:/models/a/Qwen3-8B-Q4_K_M.gguf";
    const FILE_B: &str = "D:/scan/Qwen3-8B-Q4_K_M.gguf";

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn alias(name: &str, model: &str) -> Alias {
        Alias {
            name: name.to_owned(),
            model: model.to_owned(),
        }
    }

    /// What `given` reaches among `local` and `online`, with `aliases`,
    /// `ready` loaded and every location's code `loc:` and its public name.
    fn reach(
        (local, online, aliases): (&[&str], &[&str], &[Alias]),
        ready: &[&str],
        given: &str,
        forms: Forms,
    ) -> Reached {
        let local = strings(local);
        let online = strings(online);
        let loaded = |name: &str| ready.contains(&name);
        let code = |name: &str| {
            Some(format!(
                "loc:{}",
                crate::library::hide::public_name(name).to_lowercase()
            ))
        };
        Matcher {
            local: &local,
            online: &online,
            aliases,
            loaded: &loaded,
            code: &code,
            forgiving: None,
        }
        .reach(given, forms)
    }

    fn local(name: &str) -> Reached {
        Reached::Local(name.to_owned())
    }

    #[test]
    fn s9_10_s9_9_exact_names_first_then_public_names_the_loaded_one_first() {
        let known: &[&str] = &["entry", FILE_A, FILE_B];
        let set = (known, &[][..], &[][..]);
        for forms in [Forms::Aliases, Forms::Codes] {
            assert_eq!(reach(set, &[], "entry", forms), local("entry"));
            assert_eq!(reach(set, &[], FILE_B, forms), local(FILE_B));
            // Neither loaded: the first in the library's order.
            assert_eq!(reach(set, &[], "Qwen3-8B-Q4_K_M", forms), local(FILE_A));
            // The loaded one wins.
            assert_eq!(
                reach(set, &[FILE_B], "Qwen3-8B-Q4_K_M", forms),
                local(FILE_B)
            );
            // Letter case counts; a name that is no location has no other.
            assert_eq!(reach(set, &[], "ENTRY", forms), Reached::Nothing);
            assert_eq!(reach(set, &[], "qwen3-8b-q4_k_m", forms), Reached::Nothing);
            assert_eq!(reach(set, &[], "", forms), Reached::Nothing);
        }
        // A model whose own name is a file's public name wins over the file.
        let set = (&[FILE_A, "Qwen3-8B-Q4_K_M"][..], &[][..], &[][..]);
        assert_eq!(
            reach(set, &[FILE_A], "Qwen3-8B-Q4_K_M", Forms::Aliases),
            local("Qwen3-8B-Q4_K_M")
        );
        // An online model's exact name is the online model.
        let set = (&[FILE_A][..], &["Qwen3-8B-Q4_K_M"][..], &[][..]);
        assert_eq!(
            reach(set, &[], "Qwen3-8B-Q4_K_M", Forms::Aliases),
            Reached::Online("Qwen3-8B-Q4_K_M".to_owned())
        );
    }

    #[test]
    fn s9_22_s9_10_a_repo_s_plain_name_reaches_its_preferred_quant_for_every_caller() {
        let known: &[&str] = &[
            "acme/Tiny-GGUF:Q8_0",
            "acme/Tiny-GGUF:Q4_K_M",
            "acme/Other-GGUF:F16",
            "ollama/tiny:latest",
        ];
        let set = (known, &[][..], &[alias("tiny", "acme/Tiny-GGUF")][..]);
        for forms in [Forms::Aliases, Forms::Codes] {
            // Not loaded, and without forgiving names: the preferred quant.
            assert_eq!(
                reach(set, &[], "acme/Tiny-GGUF", forms),
                local("acme/Tiny-GGUF:Q4_K_M")
            );
            assert_eq!(
                reach(set, &["acme/Tiny-GGUF:Q8_0"], "acme/Tiny-GGUF", forms),
                local("acme/Tiny-GGUF:Q4_K_M")
            );
            assert_eq!(
                reach(set, &[], "acme/Other-GGUF", forms),
                local("acme/Other-GGUF:F16")
            );
            // Exact text only; Ollama's names are not a repo's.
            assert_eq!(reach(set, &[], "acme/tiny-gguf", forms), Reached::Nothing);
            assert_eq!(reach(set, &[], "Tiny-GGUF", forms), Reached::Nothing);
            assert_eq!(reach(set, &[], "ollama/tiny", forms), Reached::Nothing);
        }
        // An alias may name a repo by its plain name.
        assert_eq!(
            reach(set, &[], "TINY", Forms::Aliases),
            local("acme/Tiny-GGUF:Q4_K_M")
        );
        // A model named exactly so, or a file whose public name it is, wins.
        let set = (
            &["acme/Tiny-GGUF:Q4_K_M", "acme/Tiny-GGUF"][..],
            &[][..],
            &[][..],
        );
        assert_eq!(
            reach(set, &[], "acme/Tiny-GGUF", Forms::Aliases),
            local("acme/Tiny-GGUF")
        );
        let cache = "D:/scan/models--acme--Tiny-GGUF/snapshots/1/Tiny-Q8_0.gguf";
        let set = (&["acme/Tiny-GGUF:Q4_K_M", cache][..], &[][..], &[][..]);
        assert_eq!(
            reach(set, &[], "acme/Tiny-GGUF", Forms::Aliases),
            local(cache)
        );
        // What counts as a repo's model.
        assert_eq!(
            super::super::repo_of("acme/Tiny-GGUF:Q4_K_M"),
            Some(("acme/Tiny-GGUF", "Q4_K_M"))
        );
        for name in [
            "ollama/tiny:latest",
            "tiny:Q4_K_M",
            "a/b/c:Q4_K_M",
            "acme/Tiny-GGUF",
            "acme/Tiny-GGUF:",
            "../x:Q4_K_M",
            "C:/models/x:Q4_K_M",
            "acme/Ti ny:Q4_K_M",
        ] {
            assert_eq!(super::super::repo_of(name), None, "{name}");
        }
    }

    #[test]
    fn s9_11_s3_11_location_codes_only_on_the_load_routes() {
        let set = (&["entry", FILE_A][..], &[][..], &[][..]);
        let code = "loc:qwen3-8b-q4_k_m";
        assert_eq!(reach(set, &[], code, Forms::Codes), local(FILE_A));
        assert_eq!(reach(set, &[], code, Forms::Aliases), Reached::Nothing);
        // Only a location has a code.
        assert_eq!(reach(set, &[], "loc:entry", Forms::Codes), Reached::Nothing);
    }

    #[test]
    fn s9_11_tokenize_and_props_take_no_alias_and_no_location_code() {
        let aliases = [alias("fast", "entry")];
        let set = (&["entry", FILE_A][..], &[][..], &aliases[..]);
        assert_eq!(reach(set, &[], "fast", Forms::Aliases), local("entry"));
        assert_eq!(reach(set, &[], "fast", Forms::Plain), Reached::Nothing);
        assert_eq!(reach(set, &[], "entry", Forms::Plain), local("entry"));
        assert_eq!(
            reach(set, &[], "Qwen3-8B-Q4_K_M", Forms::Plain),
            local(FILE_A)
        );
        assert_eq!(
            reach(set, &[], "loc:qwen3-8b-q4_k_m", Forms::Plain),
            Reached::Nothing
        );
    }

    #[test]
    fn s9_10_s9_12_an_alias_reaches_its_model_by_exact_or_public_name() {
        let aliases = [
            alias("talk", "entry"),
            alias("file", "Qwen3-8B-Q4_K_M"),
            alias("far", "gpt"),
            alias("ghost", "nowhere"),
            alias("other-alias", "talk"),
        ];
        let set = (&["entry", FILE_A][..], &["gpt"][..], &aliases[..]);
        // Spaces around and letter case do not matter.
        for given in ["talk", " TALK ", "Talk"] {
            assert_eq!(reach(set, &[], given, Forms::Aliases), local("entry"));
        }
        assert_eq!(reach(set, &[], "file", Forms::Aliases), local(FILE_A));
        assert_eq!(
            reach(set, &[], "far", Forms::Aliases),
            Reached::Online("gpt".to_owned())
        );
        // An alias whose model matches nothing, nor another alias's name.
        assert_eq!(
            reach(set, &[], "ghost", Forms::Aliases),
            Reached::Dangling("nowhere".to_owned())
        );
        assert_eq!(
            reach(set, &[], "other-alias", Forms::Aliases),
            Reached::Dangling("talk".to_owned())
        );
        // The load routes take no alias.
        assert_eq!(reach(set, &[], "talk", Forms::Codes), Reached::Nothing);
        // An alias wins over a file's public name, any letter case.
        let aliases = [alias("qwen3-8b-q4_k_m", "entry")];
        let set = (&["entry", FILE_A][..], &[][..], &aliases[..]);
        assert_eq!(
            reach(set, &[FILE_A], "Qwen3-8B-Q4_K_M", Forms::Aliases),
            local("entry")
        );
        assert_eq!(
            reach(set, &[FILE_A], "Qwen3-8B-Q4_K_M", Forms::Codes),
            local(FILE_A)
        );
    }

    #[test]
    fn s9_10_s9_13_s9_11_forgiving_names_come_last_and_only_where_given() {
        use super::super::Missing;
        use crate::library::Library;
        use crate::llama::models::Models;
        use crate::llama::scratch::Scratch;
        use crate::settings::LocalModel;

        let scratch = Scratch::new("names-forgiving");
        let hub = |name: &str, quant: &str| LocalModel {
            name: name.to_owned(),
            source: format!("acme/Qwen3-GGUF:{quant}"),
            ..LocalModel::default()
        };
        let entries = vec![hub("q8", "Q8_0"), hub("q4", "Q4_K_M")];
        let library =
            Library::new(scratch.join("models"), entries, Models::new(Vec::new(), 0)).unwrap();
        let keyed = library.keyed();
        let names = strings(&["q8", "q4"]);
        let aliases = [alias("talk", "q8"), alias("ghost", "nowhere")];
        let code = |_: &str| None;
        let reach = |given: &str, forms: Forms, forgiving: bool| {
            Matcher {
                local: &names,
                online: &[],
                aliases: &aliases,
                loaded: &|_| false,
                code: &code,
                forgiving: forgiving.then_some(keyed.as_slice()),
            }
            .reach(given, forms)
        };
        for forms in [Forms::Aliases, Forms::Codes] {
            assert_eq!(reach(" QWEN3-gguf ", forms, true), local("q4"));
            assert_eq!(reach("acme/qwen3-gguf:q8_0", forms, true), local("q8"));
            assert_eq!(reach("Qwen3-GGUF:latest", forms, true), local("q4"));
            assert_eq!(
                reach("Qwen3-GGUF:Q6_K", forms, true),
                Reached::QuantMissing(Missing {
                    model: "Qwen3-GGUF".to_owned(),
                    quant: "Q6_K".to_owned(),
                    available: strings(&["Q8_0", "Q4_K_M"]),
                })
            );
            // Not given (a keyless caller, model details, the list).
            assert_eq!(reach("qwen3-gguf", forms, false), Reached::Nothing);
            assert_eq!(reach("Q4", forms, false), Reached::Nothing);
            // An exact name comes first.
            assert_eq!(reach("q8", forms, true), local("q8"));
        }
        // An alias comes before, and one pointing at nothing stays so.
        assert_eq!(reach("TALK", Forms::Aliases, true), local("q8"));
        assert_eq!(
            reach("ghost", Forms::Aliases, true),
            Reached::Dangling("nowhere".to_owned())
        );
    }

    #[test]
    fn s9_10_s3_10_a_refusal_names_an_alias_s_model_by_its_public_name() {
        assert_eq!(missing("typo", &Reached::Nothing), "typo");
        assert_eq!(
            missing("ghost", &Reached::Dangling("nowhere".to_owned())),
            "nowhere"
        );
        assert_eq!(
            missing("ghost", &Reached::Dangling(FILE_A.to_owned())),
            "Qwen3-8B-Q4_K_M"
        );
    }
}

#[tokio::test]
async fn s9_17_s9_11_s9_12_model_details_take_an_alias_and_the_load_routes_do_not() {
    use std::sync::Arc;

    use crate::settings::Alias;

    let scratch = Scratch::new("library-alias-details");
    let models_dir = scratch.join("models");
    fs::create_dir_all(&models_dir).unwrap();
    let file = scratch.join("chat.gguf");
    fs::write(&file, b"GGUF").unwrap();
    let chat = LocalModel {
        name: "chat".to_owned(),
        source: file.to_string_lossy().into_owned(),
        ..LocalModel::default()
    };
    let library =
        Arc::new(Library::new(models_dir, vec![chat], Models::new(Vec::new(), 0)).unwrap());
    library.set_aliases(vec![
        Alias {
            name: "talk".to_owned(),
            model: "chat".to_owned(),
        },
        Alias {
            name: "ghost".to_owned(),
            model: "nowhere".to_owned(),
        },
    ]);
    assert_eq!(library.aliases().len(), 2);
    let details = Arc::clone(&library)
        .details(" TALK ".to_owned())
        .await
        .unwrap()
        .unwrap();
    let details = serde_json::to_value(&details).unwrap();
    assert_eq!(details["model"], " TALK ", "the name as given");
    assert_eq!(details["name"], "chat");
    assert!(
        Arc::clone(&library)
            .details("ghost".to_owned())
            .await
            .unwrap()
            .is_none()
    );
    // The load, unload and load-progress routes take no alias (S-9.11).
    assert!(matches!(
        Arc::clone(&library).target(Some("talk")).await.unwrap(),
        crate::library::target::Named::NotFound
    ));
    // Aliases follow an apply.
    library.set_aliases(Vec::new());
    assert!(
        Arc::clone(&library)
            .details("talk".to_owned())
            .await
            .unwrap()
            .is_none()
    );
}
