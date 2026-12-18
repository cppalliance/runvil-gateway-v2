use super::unpack;
use crate::scratch::Scratch;
use std::fs;
use std::io::Write as _;
use std::path::Path;
/// Writes a deflated zip at `path` holding `entries` (name, bytes; a name
/// ending in `/` is a folder).
pub(crate) fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        if let Some(folder) = name.strip_suffix('/') {
            writer.add_directory(folder, options).unwrap();
        } else {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
    }
    writer.finish().unwrap();
}

#[test]
fn s13_12_unpacks_into_an_emptied_staging_folder() {
    let dir = Scratch::new("unpack");
    let archive = dir.join("build.zip");
    write_zip(
        &archive,
        &[
            ("llama-server.exe", b"program"),
            ("lib/", b""),
            ("lib/ggml-vulkan.dll", b"library"),
        ],
    );
    let staging = dir.join("staging");
    fs::create_dir(&staging).unwrap();
    fs::write(staging.join("leftover"), b"old").unwrap();
    unpack(&archive, &staging).unwrap();
    assert_eq!(
        fs::read(staging.join("llama-server.exe")).unwrap(),
        b"program"
    );
    assert_eq!(
        fs::read(staging.join("lib").join("ggml-vulkan.dll")).unwrap(),
        b"library"
    );
    assert!(!staging.join("leftover").exists());
}

#[test]
fn s13_12_an_entry_landing_outside_the_staging_folder_is_refused() {
    let dir = Scratch::new("escape");
    let archive = dir.join("build.zip");
    write_zip(&archive, &[("../escaped.txt", b"x")]);
    let staging = dir.join("staging");
    let error = unpack(&archive, &staging).unwrap_err().to_string();
    assert!(
        error.starts_with("unpacking build.zip failed (the entry \"../escaped.txt\" would land outside the staging folder")
            && !dir.join("escaped.txt").exists(),
        "{error}"
    );
}

#[test]
fn s13_12_a_broken_archive_fails_the_unpacking() {
    let dir = Scratch::new("broken");
    let archive = dir.join("build.zip");
    fs::write(&archive, b"not a zip").unwrap();
    let error = unpack(&archive, &dir.join("staging"))
        .unwrap_err()
        .to_string();
    assert!(error.starts_with("unpacking build.zip failed ("), "{error}");
}

#[test]
fn s13_12_absolute_rooted_drive_and_parent_names_are_refused() {
    for name in [
        "/abs.txt",
        r"\rooted.txt",
        "C:/drive.txt",
        "C:drive.txt",
        r"c:\drive.txt",
        "a/../../up.txt",
        r"a\..\..\up.txt",
        "a/../b.txt",
    ] {
        let dir = Scratch::new("names");
        let archive = dir.join("build.zip");
        write_zip(&archive, &[(name, b"x")]);
        let staging = dir.join("staging");
        let error = unpack(&archive, &staging).unwrap_err().to_string();
        assert!(
            error.contains("would land outside the staging folder"),
            "{name}: {error}"
        );
        let left: Vec<_> = fs::read_dir(&staging).unwrap().collect();
        assert!(left.is_empty(), "{name}: {left:?}");
    }
}

// ---- .tar.gz (the .tar.gz fix): the Linux builds ----

/// One entry of a test tar file.
pub(crate) enum Item<'a> {
    File(&'a str, &'a [u8], u32),
    Dir(&'a str),
    Symlink(&'a str, &'a str),
    Hardlink(&'a str, &'a str),
    Other(&'a str, tar::EntryType),
    /// A regular file whose real name comes from a GNU long-name entry.
    LongName(&'a str),
    /// A regular file whose real name comes from a pax `path` override.
    Pax(&'a str),
}

/// Writes a gzipped tar at `path`. Names go into the header bytes as they
/// are, so a `..` or rooted name can be written.
pub(crate) fn write_tar_gz(path: &Path, items: &[Item<'_>]) {
    let encoder =
        flate2::write::GzEncoder::new(fs::File::create(path).unwrap(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    for item in items {
        if let Item::LongName(long) = item {
            let mut header = tar::Header::new_gnu();
            header.set_path("././@LongLink").unwrap();
            header.set_entry_type(tar::EntryType::GNULongName);
            let mut data = long.as_bytes().to_vec();
            data.push(0);
            header.set_size(data.len() as u64);
            header.set_cksum();
            builder.append(&header, &data[..]).unwrap();
            let mut header = tar::Header::new_gnu();
            header.set_path("short.txt").unwrap();
            header.set_size(1);
            header.set_cksum();
            builder.append(&header, &b"x"[..]).unwrap();
            continue;
        }
        if let Item::Pax(path) = item {
            builder
                .append_pax_extensions([("path", path.as_bytes())])
                .unwrap();
            let mut header = tar::Header::new_gnu();
            header.set_path("short.txt").unwrap();
            header.set_size(1);
            header.set_cksum();
            builder.append(&header, &b"x"[..]).unwrap();
            continue;
        }
        let (name, kind, link, bytes, mode): (&str, _, Option<&str>, &[u8], u32) = match item {
            Item::File(name, bytes, mode) => (name, tar::EntryType::Regular, None, bytes, *mode),
            Item::Dir(name) => (name, tar::EntryType::Directory, None, b"", 0o755),
            Item::Symlink(name, to) => (name, tar::EntryType::Symlink, Some(*to), b"", 0o777),
            Item::Hardlink(name, to) => (name, tar::EntryType::Link, Some(*to), b"", 0o644),
            Item::Other(name, kind) => (name, *kind, None, b"", 0o644),
            Item::LongName(_) | Item::Pax(_) => continue,
        };
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        if let Some(link) = link {
            header.as_old_mut().linkname[..link.len()].copy_from_slice(link.as_bytes());
        }
        header.set_entry_type(kind);
        header.set_mode(mode);
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        builder.append(&header, bytes).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap();
}

#[test]
fn s13_12_unpacks_a_tar_gz_into_an_emptied_staging_folder() {
    let dir = Scratch::new("untar");
    let archive = dir.join("llama-b1-bin-ubuntu-x64.tar.gz");
    write_tar_gz(
        &archive,
        &[
            Item::Dir("llama-b1/"),
            Item::File("llama-b1/llama-server", b"program", 0o755),
            Item::File("./top.txt", b"top", 0o644),
        ],
    );
    let staging = dir.join("staging");
    fs::create_dir(&staging).unwrap();
    fs::write(staging.join("leftover"), b"old").unwrap();
    unpack(&archive, &staging).unwrap();
    assert_eq!(
        fs::read(staging.join("llama-b1").join("llama-server")).unwrap(),
        b"program"
    );
    assert_eq!(fs::read(staging.join("top.txt")).unwrap(), b"top");
    assert!(!staging.join("leftover").exists());
}

#[cfg(unix)]
#[test]
fn s13_12_a_tar_gz_keeps_the_exec_bit() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = Scratch::new("untar_mode");
    let archive = dir.join("b.tar.gz");
    write_tar_gz(&archive, &[Item::File("llama-server", b"p", 0o755)]);
    unpack(&archive, &dir.join("staging")).unwrap();
    let mode = fs::metadata(dir.join("staging").join("llama-server"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);
}

#[test]
fn s13_12_tar_gz_absolute_rooted_drive_and_parent_names_are_refused() {
    for name in [
        "/abs.txt",
        r"\rooted.txt",
        "C:/drive.txt",
        "a/../../up.txt",
        r"a\..\..\up.txt",
        "../escaped.txt",
    ] {
        let dir = Scratch::new("untar_names");
        let archive = dir.join("build.tar.gz");
        // A harmless file first: nothing may be written when a later name is bad.
        write_tar_gz(
            &archive,
            &[
                Item::File("fine.txt", b"x", 0o644),
                Item::File(name, b"x", 0o644),
            ],
        );
        let staging = dir.join("staging");
        let error = unpack(&archive, &staging).unwrap_err().to_string();
        assert!(
            error.starts_with("unpacking build.tar.gz failed (the entry")
                && error.contains("would land outside the staging folder"),
            "{name}: {error}"
        );
        let left: Vec<_> = fs::read_dir(&staging).unwrap().collect();
        assert!(left.is_empty(), "{name}: {left:?}");
        assert!(!dir.join("escaped.txt").exists());
    }
}

#[test]
fn s13_12_tar_gz_links_become_copies_of_their_files() {
    let dir = Scratch::new("untar_links");
    let archive = dir.join("b.tar.gz");
    // The links come before their files, and one points at another link.
    write_tar_gz(
        &archive,
        &[
            Item::Symlink("lib/libfoo.so", "libfoo.so.0"),
            Item::Symlink("lib/libfoo.so.0", "libfoo.so.0.1"),
            Item::Hardlink("copy.txt", "lib/libfoo.so.0.1"),
            Item::File("lib/libfoo.so.0.1", b"library", 0o644),
        ],
    );
    let staging = dir.join("staging");
    unpack(&archive, &staging).unwrap();
    for path in ["lib/libfoo.so", "lib/libfoo.so.0", "copy.txt"] {
        let target = staging.join(path);
        assert!(
            !fs::symlink_metadata(&target).unwrap().is_symlink(),
            "{path}"
        );
        assert_eq!(fs::read(&target).unwrap(), b"library", "{path}");
    }
}

#[test]
fn s13_12_tar_gz_links_pointing_outside_or_nowhere_are_refused() {
    let outside = "which is outside the staging folder";
    let nowhere = "which the archive does not hold as a file";
    for (kind, to, reason) in [
        ("sym", "/etc/passwd", outside),
        ("sym", "../outside", outside),
        ("sym", "a/../../outside", outside),
        ("sym", "C:/x", outside),
        ("hard", "/etc/passwd", outside),
        ("hard", "../outside", outside),
        ("sym", "missing.so", nowhere),
        ("sym", "loop", nowhere),
    ] {
        let dir = Scratch::new("untar_badlinks");
        fs::write(dir.join("outside"), b"secret").unwrap();
        let archive = dir.join("b.tar.gz");
        let link = if kind == "sym" {
            Item::Symlink("loop", to)
        } else {
            Item::Hardlink("link", to)
        };
        write_tar_gz(&archive, &[link]);
        let staging = dir.join("staging");
        let error = unpack(&archive, &staging).unwrap_err().to_string();
        assert!(
            error.starts_with("unpacking b.tar.gz failed (") && error.contains(reason),
            "{to}: {error}"
        );
        let left: Vec<_> = fs::read_dir(&staging).unwrap().collect();
        assert!(left.is_empty(), "{to}: {left:?}");
        // The file outside was not copied in, and is untouched.
        assert_eq!(fs::read(dir.join("outside")).unwrap(), b"secret");
    }
}

#[test]
fn s13_12_a_bad_tar_gz_link_leaves_nothing_written() {
    for to in ["nope", "lib"] {
        // A missing target, and a folder as target.
        let dir = Scratch::new("untar_nothing");
        let archive = dir.join("b.tar.gz");
        write_tar_gz(
            &archive,
            &[
                Item::File("a.so", b"a", 0o644),
                Item::Dir("lib/"),
                Item::Symlink("l", to),
            ],
        );
        let staging = dir.join("staging");
        let error = unpack(&archive, &staging).unwrap_err().to_string();
        assert!(error.contains("does not hold as a file"), "{error}");
        let left: Vec<_> = fs::read_dir(&staging).unwrap().collect();
        assert!(left.is_empty(), "{to}: {left:?}");

        let folder = dir.join("build");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("llama-server"), b"program").unwrap();
        super::unpack_beside(&archive, &folder).unwrap_err();
        let names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["llama-server"], "{to}");
    }
}

#[test]
fn s13_12_a_tar_gz_long_name_or_pax_path_with_parent_is_refused() {
    let long = format!("{}/../../escaped.txt", "d".repeat(120));
    for item in [Item::LongName(&long), Item::Pax(&long)] {
        let dir = Scratch::new("untar_long");
        let archive = dir.join("b.tar.gz");
        write_tar_gz(&archive, &[item]);
        let staging = dir.join("staging");
        let error = unpack(&archive, &staging).unwrap_err().to_string();
        assert!(
            error.contains("would land outside the staging folder"),
            "{error}"
        );
        let left: Vec<_> = fs::read_dir(&staging).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
        assert!(!dir.join("escaped.txt").exists());
    }
}

#[cfg(unix)]
#[test]
fn s13_12_unpacked_files_never_keep_setuid_or_sticky_bits() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = Scratch::new("untar_setuid");
    let archive = dir.join("b.tar.gz");
    write_tar_gz(&archive, &[Item::File("llama-server", b"p", 0o4755)]);
    unpack(&archive, &dir.join("staging")).unwrap();
    let mode = fs::metadata(dir.join("staging").join("llama-server"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o755);
}

#[test]
fn s13_12_tar_gz_devices_and_fifos_are_refused() {
    for kind in [
        tar::EntryType::Char,
        tar::EntryType::Block,
        tar::EntryType::Fifo,
    ] {
        let dir = Scratch::new("untar_devices");
        let archive = dir.join("b.tar.gz");
        write_tar_gz(&archive, &[Item::Other("dev", kind)]);
        let error = unpack(&archive, &dir.join("staging"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("not a file, folder or link"), "{error}");
    }
}

#[test]
fn s13_12_a_broken_tar_gz_fails_the_unpacking() {
    let dir = Scratch::new("untar_broken");
    let archive = dir.join("build.tar.gz");
    fs::write(&archive, b"not a tar").unwrap();
    let error = unpack(&archive, &dir.join("staging"))
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with("unpacking build.tar.gz failed ("),
        "{error}"
    );
}

#[test]
fn s13_12_an_archive_that_is_not_zip_or_tar_gz_is_refused() {
    let dir = Scratch::new("untar_kind");
    let archive = dir.join("build.7z");
    fs::write(&archive, b"x").unwrap();
    let staging = dir.join("staging");
    fs::create_dir(&staging).unwrap();
    fs::write(staging.join("keep"), b"k").unwrap();
    let error = unpack(&archive, &staging).unwrap_err().to_string();
    assert_eq!(
        error,
        "unpacking build.7z failed (only .zip, .tar.gz and .tgz files can be unpacked)"
    );
    assert!(staging.join("keep").exists());
    let error = super::unpack_beside(&archive, &dir.join("beside"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("only .zip, .tar.gz and .tgz"), "{error}");
}

#[test]
fn s13_12_unpacks_a_tgz_archive() {
    for name in ["build.tgz", "BUILD.TGZ"] {
        let dir = Scratch::new("untgz");
        let archive = dir.join(name);
        write_tar_gz(
            &archive,
            &[
                Item::Dir("llama-b1/"),
                Item::File("llama-b1/llama-server", b"program", 0o755),
                Item::File("lib/libfoo.so.0", b"library", 0o644),
                Item::Symlink("lib/libfoo.so", "libfoo.so.0"),
            ],
        );
        let staging = dir.join("staging");
        fs::create_dir(&staging).unwrap();
        fs::write(staging.join("leftover"), b"old").unwrap();
        unpack(&archive, &staging).unwrap();
        assert_eq!(
            fs::read(staging.join("llama-b1").join("llama-server")).unwrap(),
            b"program",
            "{name}"
        );
        assert_eq!(
            fs::read(staging.join("lib").join("libfoo.so")).unwrap(),
            b"library",
            "{name}"
        );
        assert!(!staging.join("leftover").exists(), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn s13_12_a_zip_keeps_unix_permissions_without_setuid_or_sticky_bits() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = Scratch::new("unzip_mode");
    let archive = dir.join("build.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o4755);
    writer.start_file("llama-server", options).unwrap();
    writer.write_all(b"program").unwrap();
    writer.finish().unwrap();
    unpack(&archive, &dir.join("staging")).unwrap();
    let mode = fs::metadata(dir.join("staging").join("llama-server"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o755);
}

#[test]
fn s13_17_a_tar_gz_unpacks_beside_what_is_there() {
    let dir = Scratch::new("untar_beside");
    let archive = dir.join("cudart-llama-b1-bin-ubuntu-x64.tar.gz");
    write_tar_gz(
        &archive,
        &[
            Item::File("libcudart.so.12.4", b"nvidia", 0o644),
            Item::Symlink("libcudart.so.12", "libcudart.so.12.4"),
        ],
    );
    let folder = dir.join("build");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("llama-server"), b"program").unwrap();
    super::unpack_beside(&archive, &folder).unwrap();
    assert_eq!(fs::read(folder.join("llama-server")).unwrap(), b"program");
    assert_eq!(fs::read(folder.join("libcudart.so.12")).unwrap(), b"nvidia");
}
