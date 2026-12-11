use std::path::Path;

use super::repo_path;

#[test]
fn s15_41_a_version_found_on_the_computer_is_named_by_its_path_in_the_repo() {
    let repo = Path::new("models").join("org").join("repo");
    // The models folder keeps the repo's own paths.
    assert_eq!(
        repo_path(&repo.join("sub").join("m-F16.gguf"), &repo),
        "sub/m-F16.gguf"
    );
    assert_eq!(repo_path(&repo.join("m-F16.gguf"), &repo), "m-F16.gguf");
    // The Hugging Face cache: below `snapshots/<revision>/`.
    let cached = Path::new("hub")
        .join("models--org--repo")
        .join("snapshots")
        .join("abc123")
        .join("sub")
        .join("m-F16.gguf");
    assert_eq!(repo_path(&cached, &repo), "sub/m-F16.gguf");
    // Anywhere else: the file's name.
    assert_eq!(
        repo_path(Path::new("elsewhere").join("m.gguf").as_path(), &repo),
        "m.gguf"
    );
}
