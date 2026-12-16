use crate::ConfiguredLayers as GpuLayers;
use crate::ConfiguredModel as LocalModel;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
use serde_json::json;
use std::sync::Arc;

type Library = super::Library<Models>;

#[tokio::test]
async fn s9_17_s10_6_load_settings_are_the_settings_in_effect_never_the_environment() {
    let scratch = Scratch::new("library-load-settings");
    let entry: LocalModel = toml::from_str(
        "name = \"m\"\nsource = \"C:/missing/m.gguf\"\ncontext = 4096\nparallel = 2\n\
         gpu_layers = 5\nextra_args = [\"--threads\", \"3\"]\nenv = { RGW_NAME = \"env-value-never-shown\" }\n",
    )
    .unwrap();
    let models = Models::new(["m".to_owned()], 0);
    let library =
        Arc::new(Library::new(scratch.join("models"), vec![entry], models.clone()).unwrap());
    let details = |library: &Arc<Library>| {
        let library = Arc::clone(library);
        async move {
            let details = library.details("m".to_owned()).await.unwrap().unwrap();
            serde_json::to_value(&details).unwrap()
        }
    };
    let shown = details(&library).await;
    assert!(
        !shown.to_string().contains("env-value-never-shown"),
        "{shown}"
    );
    assert_eq!(
        shown["load_settings"],
        json!({
            "context": 4096, "gpu_layers": 5, "parallel": 2,
            "extra_args": ["--threads", "3"], "gpus": null, "tensor_split": null,
        })
    );
    models.set_sticky_layers("m", GpuLayers::LlamaCpp);
    assert_eq!(details(&library).await["load_settings"]["gpu_layers"], -1);
    models.set_sticky_layers("m", GpuLayers::Auto);
    assert_eq!(
        details(&library).await["load_settings"]["gpu_layers"],
        "auto"
    );
}
