//! End-to-end checks of the `dutchman` binary.
// Tests run their programs directly.
#![allow(clippy::disallowed_methods)]
// Test helpers outside `#[test]` functions are not covered by clippy.toml's test allowances.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::Mutex;

// A fork must not inherit a write descriptor for an executable another test will run.
// Hold this through each spawn (which waits for exec) and each executable publication.
static EXECUTABLE_PUBLICATION: Mutex<()> = Mutex::new(());

trait TestCommand {
    fn test_spawn(&mut self) -> std::io::Result<Child>;
    fn test_output(&mut self) -> std::io::Result<Output>;
}

impl TestCommand for Command {
    fn test_spawn(&mut self) -> std::io::Result<Child> {
        let mut retries = 0;
        loop {
            let result = {
                let _guard = EXECUTABLE_PUBLICATION.lock().unwrap();
                self.spawn()
            };
            match result {
                Err(error)
                    if error.kind() == std::io::ErrorKind::ExecutableFileBusy && retries < 5 =>
                {
                    retries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                result => return result,
            }
        }
    }

    fn test_output(&mut self) -> std::io::Result<Output> {
        self.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .test_spawn()?
            .wait_with_output()
    }
}

fn dutchman(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .env("DUTCHMAN_NO_TRASH", "1")
        // Never pick up a SolidCraft installed on the test machine.
        .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none")
        .args(args)
        .test_output()
        .unwrap()
}

#[test]
fn version_alone_is_one_line_and_verbose_adds_the_commit() {
    let line = format!("dutchman {}\n", dutchman::BUILD_VERSION);
    for args in [["--version"], ["-V"]] {
        let out = dutchman(&args);
        assert!(out.status.success(), "{args:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), line, "{args:?}");
    }
    let commit = dutchman::identity::stated_commit().unwrap_or("unknown");
    for args in [["--version", "--verbose"], ["--verbose", "--version"]] {
        let out = dutchman(&args);
        assert!(out.status.success(), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("{line}commit {commit}\n"),
            "{args:?}"
        );
    }
}

/// The synthetic cube plus generated padding: only metadata cost changes, not geometry.
fn memory_budget_cube(folder: &std::path::Path) -> String {
    use std::io::Write;
    let path = folder.join("budget-cube.f3d");
    let mut source =
        zip::ZipArchive::new(std::fs::File::open(fixture("generated_unit_cube.f3d")).unwrap())
            .unwrap();
    let mut target = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for index in 0..source.len() {
        let mut member = source.by_index(index).unwrap();
        let name = member.name().unwrap().into_owned();
        target.start_file(name, options).unwrap();
        std::io::copy(&mut member, &mut target).unwrap();
    }
    target.start_file("memory-budget.bin", options).unwrap();
    target.write_all(&vec![0; 1 << 20]).unwrap();
    target.finish().unwrap();
    path.to_str().unwrap().to_owned()
}

/// Preflight fits, but the calibrated extra check does not. Held memory stays below
/// the separate mapping-stop threshold, so the test reaches checking.
fn memory_between_conversion_and_check(input: &str) -> (String, u64) {
    let options = dutchman::ConvertOptions::default();
    let path = std::path::Path::new(input);
    let conversion = dutchman::choices::estimate_with_options(
        path,
        &options.choices(),
        &dutchman::ConvertOptions {
            no_verify: true,
            ..options.clone()
        },
    )
    .unwrap();
    let needed = dutchman::stop::history_check_bytes(path, &options).unwrap();
    assert!(needed > conversion.peak_bytes);
    let available = conversion.peak_bytes + (needed - conversion.peak_bytes) / 2;
    (format!("100000000,{available}"), available)
}

#[cfg(feature = "pilot")]
#[test]
fn pilot_help_names_the_embedded_command() {
    let _integration_test = crate::parallel_test();
    for args in [vec!["pilot", "--help"], vec!["pilot"]] {
        let out = dutchman(&args);
        assert!(out.status.success());
        let help = String::from_utf8_lossy(&out.stdout);
        assert!(help.contains("Usage:\n  dutchman pilot how"), "{help}");
        assert!(!help.contains("dutchman-pilot how"), "{help}");
    }
    let out = dutchman(&["pilot", "model", "--help"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Usage: dutchman pilot model"));
}

#[cfg(feature = "pilot")]
#[test]
fn pilot_dispatches_and_reports_errors() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["pilot", "how", "round all edges 3 mm"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("solid.fillet"));

    let dir = tempfile::tempdir().unwrap();
    let missing_log = dir.path().join("missing.jsonl");
    let out = dutchman(&["pilot", "log-summary", missing_log.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("dutchman: "));

    let out = dutchman(&["pilot", "model", "--upstream-timeout", "0"]);
    assert_eq!(out.status.code(), Some(2));
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("--upstream-timeout"), "{error}");
    assert!(error.contains("1..=3600"), "{error}");
}

#[cfg(not(feature = "pilot"))]
#[test]
fn pilot_is_absent_without_the_feature() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["--help"]);
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("pilot"));
    let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .args(["pilot", "--help"])
        .env("PATH", "")
        .test_output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "dutchman: `dutchman pilot` is not installed; get it at https://github.com/dutchman-cad/pilot\n");
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dutchman-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn convert_reports_unreadable_solidworks_assembly_cleanly() {
    let _integration_test = crate::parallel_test();
    let input = scratch("assembly.sldasm");
    std::fs::write(&input, b"not really an assembly").unwrap();
    let output = scratch("assembly.solidcraft");

    let out = dutchman(&["convert", input.to_str().unwrap(), output.to_str().unwrap()]);

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("cannot read"), "{stderr}");
    assert!(!output.exists(), "no output file is created on failure");
}

#[test]
fn oversized_input_reports_size_cap_and_next_step() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("oversized.f3d");
    let output = dir.path().join("out.solidcraft");
    let cap = dutchman_core::MAX_INPUT_BYTES;
    let size = cap + 1;
    // Synthetic sparse zeros: metadata must reject this before reading or decoding it.
    std::fs::File::create(&input)
        .unwrap()
        .set_len(size)
        .unwrap();
    for command in ["inspect", "convert"] {
        for json in [false, true] {
            let mut args = vec![command, input.to_str().unwrap()];
            if command == "convert" {
                args.push(output.to_str().unwrap());
            }
            if json {
                args.push("--json");
            }
            let out = dutchman(&args);
            assert_eq!(out.status.code(), Some(1));
            let message = if json {
                let report = json_of(&out);
                assert_eq!(report["ok"], false);
                report["error"]["message"].as_str().unwrap().to_owned()
            } else {
                String::from_utf8_lossy(&out.stderr).into_owned()
            };
            assert!(message.contains(&format!("{size} bytes")), "{message}");
            assert!(message.contains(&format!("{cap}-byte limit")), "{message}");
            assert!(
                message.contains("Split the design into smaller files in the source CAD program"),
                "{message}"
            );
            assert!(!output.exists(), "no design is written on failure");
        }
    }
}

#[test]
fn convert_synthetic_igs_directs_to_solidcraft_without_writing_files() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("synthetic.igs");
    let output = dir.path().join("converted").join("design.solidcraft");
    // Authored empty IGES envelope; refusal must not depend on geometry decoding.
    let contents = format!(
        "{:<72}S      1\n{:<72}T      1\n",
        "Synthetic IGES refusal test", "S      1G      0D      0P      0"
    );
    std::fs::write(&input, &contents).unwrap();

    let out = dutchman(&["convert", input.to_str().unwrap(), output.to_str().unwrap()]);

    // docs/formats.md documents exit 1 and this exact menu path.
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "dutchman: Dutchman doesn't convert IGES yet: open it in SolidCraft directly (File > Import).\n"
    );
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "IGES .igs: open it in SolidCraft directly\n"
    );
    let remaining: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(remaining, vec![input.clone()]);
    assert_eq!(std::fs::read_to_string(input).unwrap(), contents);
}

#[test]
fn iges_is_refused_before_decoding_in_text_and_json() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.solidcraft");
    let reason =
        "Dutchman doesn't convert IGES yet: open it in SolidCraft directly (File > Import).";
    for suffix in ["igs", "iges", "IGS", "IGES"] {
        let input = dir.path().join(format!("design.{suffix}"));
        std::fs::write(&input, b"not IGES data").unwrap();
        for command in ["convert", "inspect"] {
            for json in [false, true] {
                let mut args = vec![command, input.to_str().unwrap()];
                if command == "convert" {
                    args.push(output.to_str().unwrap());
                }
                if json {
                    args.push("--json");
                }
                let out = dutchman(&args);
                assert_eq!(out.status.code(), Some(1));
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                if json {
                    let report = json_of(&out);
                    assert_eq!(report["ok"], false);
                    assert_eq!(report["input"]["format"], "iges");
                    assert_eq!(report["input"]["extension"], suffix);
                    assert_eq!(report["input"]["words"], "open it in SolidCraft directly");
                    assert_eq!(report["error"]["message"], reason);
                    assert_eq!(report["error"]["stage"], "decode");
                    assert_eq!(report["error"]["upstream"], serde_json::Value::Null);
                } else {
                    let message = if command == "inspect" {
                        format!(
                            "dutchman: IGES (.igs, .iges): not supported yet. {reason} See `dutchman formats` or docs/formats.md for supported formats."
                        )
                    } else {
                        format!("dutchman: {reason}")
                    };
                    assert_text_error_with_progress(&out, &input, &message);
                    if command == "convert" {
                        assert_eq!(
                            stdout,
                            format!("IGES .{suffix}: open it in SolidCraft directly\n")
                        );
                    } else {
                        assert!(stdout.is_empty());
                    }
                }
                assert!(!stdout.contains("Want to help"));
                assert!(!stderr.contains("Want to help"));
                assert!(!output.exists());
            }
        }
    }
}

#[test]
fn batch_refuses_iges_without_inviting_test_files_and_continues_other_formats() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let inputs = dir.path().join("inputs");
    let outputs = dir.path().join("outputs");
    std::fs::create_dir(&inputs).unwrap();
    let first = inputs.join("first.igs");
    let second = inputs.join("second.iges");
    for path in [&first, &second] {
        std::fs::write(path, b"not IGES data").unwrap();
    }
    let reason =
        "Dutchman doesn't convert IGES yet: open it in SolidCraft directly (File > Import).";
    for directory in [false, true] {
        for json in [false, true] {
            let mut args = vec!["convert-all", "--out-dir", outputs.to_str().unwrap()];
            if directory {
                args.push(inputs.to_str().unwrap());
            } else {
                args.extend([first.to_str().unwrap(), second.to_str().unwrap()]);
            }
            if json {
                args.push("--json");
            }
            let out = dutchman(&args);
            assert_eq!(out.status.code(), Some(1));
            if json {
                let report = json_of(&out);
                assert_eq!(report["converted"], 0);
                let results = report["results"].as_array().unwrap();
                assert_eq!(results.len(), 2);
                for result in results {
                    assert_eq!(result["ok"], false);
                    assert_eq!(result["input"]["format"], "iges");
                    assert_eq!(result["error"]["message"], reason);
                }
            } else {
                let text = String::from_utf8_lossy(&out.stdout);
                assert_eq!(text.matches(reason).count(), 2);
                assert!(!text.contains("Want to help"));
            }
            assert!(!outputs.join("first.sc").exists());
            assert!(!outputs.join("second.sc").exists());
        }
    }
    std::fs::copy(fixture("generated_unit_cube.f3d"), inputs.join("cube.f3d")).unwrap();
    let out = dutchman(&[
        "convert-all",
        inputs.to_str().unwrap(),
        "--out-dir",
        outputs.to_str().unwrap(),
        "--no-verify",
        "--json",
    ]);
    let report = json_of(&out);
    assert_eq!(report["converted"], 1);
    assert_eq!(report["failed"], 2);
    assert!(outputs.join("cube.sc").is_file());
}

fn assert_convert_refuses_input_output(input: &std::path::Path, output: &std::path::Path) {
    let original = std::fs::read(input).unwrap();
    let entries = || {
        let mut names: Vec<_> = std::fs::read_dir(input.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let before = entries();
    for replace in [None, Some("--replace"), Some("--force")] {
        for json in [false, true] {
            let mut args = vec![
                "convert",
                input.to_str().unwrap(),
                "-o",
                output.to_str().unwrap(),
            ];
            args.extend(replace);
            if json {
                args.push("--json");
            }
            let result = dutchman(&args);
            assert!(!result.status.success());
            let message = if json {
                let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
                assert_eq!(report["ok"], false);
                report["error"]["message"].as_str().unwrap().to_owned()
            } else {
                String::from_utf8_lossy(&result.stderr).into_owned()
            };
            assert!(message.contains("is the input file"), "{message}");
            assert!(message.contains("choose another output"), "{message}");
            assert_eq!(std::fs::read(input).unwrap(), original);
            assert_eq!(std::fs::read(output).unwrap(), original);
            assert_eq!(entries(), before, "no numbered outputs or side files");
        }
    }
}

#[test]
fn convert_refuses_input_output_same_path() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("cube.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    assert_convert_refuses_input_output(&input, &input);
    assert_convert_refuses_input_output(&input, &dir.path().join("./cube.f3d"));
}

#[cfg(unix)]
#[test]
fn convert_refuses_input_output_symlink() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("cube.f3d");
    let output = dir.path().join("alias.sc");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    std::os::unix::fs::symlink(&input, &output).unwrap();
    assert_convert_refuses_input_output(&input, &output);
    assert!(std::fs::symlink_metadata(&output)
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn convert_refuses_input_output_different_case() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("cube.f3d");
    let output = dir.path().join("CUBE.F3D");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    // Exercise the filesystem's actual case-insensitive alias, when available.
    if output.exists() {
        assert_convert_refuses_input_output(&input, &output);
    }
}

#[test]
fn convert_rejects_wrong_output_extension() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["convert", "part.f3d", "part.step"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("output must be a .sc file"));
}

#[test]
fn convert_rejects_unknown_input() {
    let _integration_test = crate::parallel_test();
    let input = scratch("notes.txt");
    std::fs::write(&input, b"hello").unwrap();
    let out = dutchman(&["convert", input.to_str().unwrap(), "x.solidcraft"]);
    assert_eq!(out.status.code(), Some(1));
    let converts = dutchman_core::Format::supported_names();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!(
            "Dutchman does not convert this kind of file. It converts {converts}."
        )),
        "{stderr}"
    );
}

#[test]
fn convert_dash_reports_unsupported_streams() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("design.sc");
    let input = fixture("generated_unit_cube.f3d");
    for (source, target, stream, alternative) in [
        ("-", output.to_str().unwrap(), "stdin", "original extension"),
        (input.as_str(), "-", "stdout", "design.sc"),
    ] {
        for json in [false, true] {
            let mut args = vec!["convert", source, target];
            if json {
                args.push("--json");
            }
            let out = dutchman(&args);
            assert_eq!(out.status.code(), Some(1));
            let report;
            let message = if json {
                report = json_of(&out);
                report["error"]["message"].as_str().unwrap()
            } else {
                std::str::from_utf8(&out.stderr).unwrap()
            };
            assert!(message.contains(stream), "{message}");
            assert!(message.contains("not supported yet"), "{message}");
            assert!(message.contains(alternative), "{message}");
            assert!(!output.exists());
        }
    }
}

#[test]
fn convert_reports_missing_input() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["convert", "/nonexistent/part.f3d", "x.solidcraft"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn convert_names_missing_output_folder_and_explains_creation() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("missing folder").join("nested");
    let output = folder.join("cube.sc");
    let input = fixture("generated_unit_cube.f3d");
    for json in [false, true] {
        let mut args = vec![
            "convert",
            input.as_str(),
            output.to_str().unwrap(),
            "--no-verify",
        ];
        if json {
            args.push("--json");
        }
        let out = dutchman(&args);
        assert_eq!(out.status.code(), Some(1));
        let message = if json {
            json_of(&out)["error"]["message"]
                .as_str()
                .unwrap()
                .to_owned()
        } else {
            String::from_utf8_lossy(&out.stderr).into_owned()
        };
        assert!(message.contains(&folder.display().to_string()), "{message}");
        assert!(message.contains("does not exist"), "{message}");
        assert!(message.contains("Dutchman does not create it"), "{message}");
        assert!(
            message.contains("Create the folder and try again"),
            "{message}"
        );
        assert!(!folder.exists());
        assert!(!output.exists());
    }
}

#[test]
fn an_unreadable_archive_suggests_recovery_in_text_and_json() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("incomplete.f3d");
    let output = dir.path().join("out.solidcraft");
    std::fs::write(&input, b"not an archive").unwrap();
    let args = [input.to_str().unwrap(), output.to_str().unwrap()];
    let text = dutchman(&["convert", args[0], args[1]]);
    assert_eq!(text.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(stderr.contains("download or copy it again"), "{stderr}");
    assert!(stderr.contains("check its extension"), "{stderr}");
    assert!(
        stderr.contains("template=file-did-not-convert.yml"),
        "{stderr}"
    );
    let json = dutchman(&["convert", "--json", args[0], args[1]]);
    assert_eq!(json.status.code(), Some(1));
    assert_progress_json(&json);
    let report = json_of(&json);
    assert_eq!(report["error"]["stage"], "decode");
    assert_eq!(report["error"]["upstream"], "cadmpeg");
    let message = report["error"]["message"].as_str().unwrap();
    assert_text_error_with_progress(&text, &input, &format!("dutchman: {message}"));
    assert!(!output.exists());
}

#[test]
fn missing_arguments_is_a_usage_error() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["convert"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn convert_writes_a_solidcraft_design_from_f3d() {
    let _integration_test = crate::parallel_test();
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../dutchman-core/tests/fixtures/generated_unit_cube.f3d"
    );
    let output = scratch("cube.solidcraft");

    let out = dutchman(&["convert", input, output.to_str().unwrap()]);

    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(std::fs::read(&output).unwrap().starts_with(b"PK\x03\x04"));
}

#[test]
fn convert_reads_a_read_only_input_file() {
    let _integration_test = crate::parallel_test();
    convert_read_only_input(false);
}

// Windows' read-only directory attribute does not restrict creating children.
#[cfg(unix)]
#[test]
fn convert_reads_an_input_in_a_read_only_folder() {
    let _integration_test = crate::parallel_test();
    convert_read_only_input(true);
}

fn convert_read_only_input(read_only_folder: bool) {
    struct RestorePermissions(PathBuf, std::fs::Permissions);

    impl Drop for RestorePermissions {
        fn drop(&mut self) {
            // Restore even after an assertion fails, so TempDir can clean up.
            std::fs::set_permissions(&self.0, self.1.clone()).unwrap();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let inputs = dir.path().join("inputs");
    let outputs = dir.path().join("outputs");
    std::fs::create_dir(&inputs).unwrap();
    std::fs::create_dir(&outputs).unwrap();
    let input = inputs.join("cube.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    let original = std::fs::read(&input).unwrap();
    let protected = if read_only_folder { &inputs } else { &input };
    let permissions = std::fs::metadata(protected).unwrap().permissions();
    let _restore = RestorePermissions(protected.clone(), permissions.clone());
    let mut read_only = permissions;
    if read_only_folder {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            read_only.set_mode(0o555);
        }
    } else {
        read_only.set_readonly(true);
    }
    std::fs::set_permissions(protected, read_only).unwrap();
    // Compare the permissions the OS stored, including Unix file-type bits.
    let read_only = std::fs::metadata(protected).unwrap().permissions();
    let source_modified = std::fs::metadata(&input).unwrap().modified().unwrap();
    let folder_modified = std::fs::metadata(&inputs).unwrap().modified().unwrap();
    let output = outputs.join("cube.solidcraft");

    let out = dutchman(&[
        "convert",
        "--json",
        input.to_str().unwrap(),
        output.to_str().unwrap(),
    ]);

    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(json_of(&out)["ok"], true);
    assert!(std::fs::read(&output).unwrap().starts_with(b"PK\x03\x04"));
    assert!(output.with_extension("link.json").is_file());
    assert_eq!(std::fs::read(&input).unwrap(), original);
    assert_eq!(
        std::fs::metadata(&input).unwrap().modified().unwrap(),
        source_modified
    );
    assert_eq!(
        std::fs::metadata(protected).unwrap().permissions(),
        read_only
    );
    let entries: Vec<_> = std::fs::read_dir(&inputs)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries, vec![input]);
    // Creating and removing a temporary sibling also changes the directory mtime.
    assert_eq!(
        std::fs::metadata(&inputs).unwrap().modified().unwrap(),
        folder_modified
    );
}

#[test]
fn convert_leaves_no_file_when_the_input_has_no_geometry() {
    let _integration_test = crate::parallel_test();
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../dutchman-core/tests/fixtures/container_metadata_only.f3d"
    );
    let output = scratch("empty.solidcraft");

    let out = dutchman(&["convert", input, output.to_str().unwrap()]);

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no geometry could be read"), "{stderr}");
    assert!(!output.exists(), "no output file is created on failure");
}

#[test]
fn convert_says_a_design_without_geometry_is_empty_in_text_and_json() {
    let _integration_test = crate::parallel_test();
    let input = fixture("empty_export.step");
    let output = scratch("no-shapes.solidcraft");

    let text = dutchman(&["convert", &input, output.to_str().unwrap()]);
    assert_eq!(text.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(stderr.contains("contains no shapes"), "{stderr}");

    let out = dutchman(&["convert", "--json", &input, output.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    let report = json_of(&out);
    assert_eq!(report["ok"], false);
    assert_eq!(report["error"]["cause"], "empty_export");
    assert_eq!(report["error"]["stage"], "input");
    assert!(report["error"]["message"]
        .as_str()
        .unwrap()
        .contains("contains no shapes"));
    assert!(!output.exists(), "no output file is created on failure");
}

#[test]
fn convert_reports_what_became_of_the_history() {
    let _integration_test = crate::parallel_test();
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../dutchman-core/tests/fixtures/generated_unit_cube.f3d"
    );

    let out = dutchman(&[
        "convert",
        input,
        scratch("flat.solidcraft").to_str().unwrap(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("geometry without history")
            && !stderr.contains("history: flattened:"),
        "{stderr}"
    );

    let out = dutchman(&[
        "convert",
        "--import-only",
        input,
        scratch("import.solidcraft").to_str().unwrap(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Info: history: not written (--import-only)"),
        "{stderr}"
    );
}

#[test]
fn solidcraft_and_no_verify_conflict() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&[
        "convert",
        "--no-verify",
        "--solidcraft",
        "/x",
        "a.f3d",
        "b.solidcraft",
    ]);
    assert_eq!(out.status.code(), Some(2));
}

fn fixture(name: &str) -> String {
    format!(
        "{}/../dutchman-core/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn json_of(out: &Output) -> serde_json::Value {
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn write_replay_writes_the_script_beside_the_design() {
    let _integration_test = crate::parallel_test();
    let output = scratch("replay.sc");
    let script = output.with_extension("replay.json");
    let _ = std::fs::remove_file(&script);
    let out = dutchman(&[
        "convert",
        "--json",
        "--no-verify",
        "--write-replay",
        &fixture("synthetic_cube.ipt"),
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let report = json_of(&out);
    assert_eq!(report["replay_script"], script.display().to_string());
    let text = std::fs::read_to_string(&script).unwrap();
    let commands: serde_json::Value = serde_json::from_str(&text).unwrap();
    let commands = commands.as_array().unwrap();
    assert_eq!(commands.len() % 2, 0);
    for pair in commands.chunks(2) {
        assert_eq!(pair[0]["command"], "timeline.roll_to");
        assert_eq!(pair[1]["command"], "document.inspect");
    }
}

#[test]
fn convert_json_reports_what_was_written() {
    let _integration_test = crate::parallel_test();
    let output = scratch("json.solidcraft");
    let out = dutchman(&[
        "convert",
        "--json",
        "--no-verify",
        &fixture("synthetic_cube.ipt"),
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert_progress_json(&out);
    let report = json_of(&out);
    assert_eq!(report["schema"], "dutchman.convert/1");
    assert_eq!(report["ok"], true);
    assert_eq!(report["input"]["format"], "inventor_part");
    assert_eq!(
        report["input"]["words"],
        dutchman_core::Format::InventorPart.words()
    );
    assert_eq!(report["output"]["path"], output.to_str().unwrap());
    assert_eq!(report["output"]["format"], "solidcraft/23");
    assert_eq!(report["mode"], "import");
    assert_eq!(report["verification"]["status"], "not_applicable");
    assert_eq!(report["history"]["total"], 0);
    let loss = &report["losses"][0];
    for key in ["level", "code", "subject", "message"] {
        assert!(loss.get(key).is_some(), "{key}: {loss}");
    }
}

#[test]
fn convert_writes_an_openscad_script_as_parameters_and_features() {
    let _integration_test = crate::parallel_test();
    let output = scratch("openscad.sc");
    let out = dutchman(&[
        "convert",
        "--json",
        "--no-verify",
        &fixture("openscad/cube_with_hole.scad"),
        output.to_str().unwrap(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = json_of(&out);
    assert_eq!(report["ok"], true);
    assert_eq!(report["input"]["format"], "openscad");
    assert_eq!(report["mode"], "history");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
    let document: serde_json::Value =
        serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
    assert_eq!(document["params"].as_array().unwrap().len(), 4);
    assert_eq!(document["features"][0]["type"], "box");
    let formats = json_of(&dutchman(&["formats", "--json"]));
    let row = formats["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "openscad")
        .unwrap();
    assert_eq!(row["status"], "converts");
    assert_eq!(row["extensions"], serde_json::json!(["scad"]));
}

#[test]
fn convert_json_reports_a_failure() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&[
        "convert",
        "--json",
        &fixture("container_metadata_only.f3d"),
        scratch("never.solidcraft").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    let report = json_of(&out);
    assert_eq!(report["ok"], false);
    assert!(report["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no geometry could be read"));
}

#[test]
fn inspect_unsupported_formats_explain_support_and_exit_one() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    for (extension, name) in [("igs", "IGES"), ("slddrw", "SolidWorks"), ("unknown", "")] {
        let input = dir.path().join(format!("design.{extension}"));
        // Synthetic placeholders: unsupported formats must be refused before decoding.
        std::fs::write(&input, b"synthetic unsupported input").unwrap();
        for flags in [&[][..], &["--quiet"][..]] {
            let mut args = vec!["inspect", input.to_str().unwrap()];
            args.extend_from_slice(flags);
            let out = dutchman(&args);
            assert_eq!(out.status.code(), Some(1));
            assert!(out.stdout.is_empty());
            let message = String::from_utf8_lossy(&out.stderr);
            for expected in [
                "not supported yet",
                name,
                "dutchman formats",
                "docs/formats.md",
            ] {
                assert!(
                    message.contains(expected),
                    "missing {expected:?}: {message}"
                );
            }
        }
    }
}

#[test]
fn inspect_json_shows_what_would_map_without_writing() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&[
        "inspect",
        "--json",
        &fixture("design_sketch_constraints.f3d"),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let report = json_of(&out);
    assert_eq!(report["schema"], "dutchman.inspect/1");
    assert_eq!(report["geometry"]["bodies"], 1);
    // The synthetic sheet cannot supply an imported body; its sketch is what is written.
    assert_eq!(report["mode"], "history");
    assert_eq!(report["history"]["mapped"], 1);
    assert_eq!(report["history"]["total"], 1);
    let feature = &report["history"]["features"][0];
    assert_eq!(feature["kind"], "sketch");
    assert_eq!(feature["status"], "mapped");
    assert_eq!(
        report["conversion"],
        serde_json::json!({"possible": true, "reason": null})
    );
    let text = dutchman(&["inspect", &fixture("design_sketch_constraints.f3d")]);
    assert!(!String::from_utf8_lossy(&text.stdout).contains("converting it fails"));
    let cube = json_of(&dutchman(&[
        "inspect",
        "--json",
        &fixture("generated_unit_cube.f3d"),
    ]));
    assert_eq!(
        cube["conversion"],
        serde_json::json!({"possible": true, "reason": null})
    );
}

#[test]
fn inspect_json_names_what_blocks_a_solidworks_history() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["inspect", "--json", &fixture("body_history.sldprt")]);
    assert_eq!(out.status.code(), Some(0));
    let report = json_of(&out);
    assert_eq!(report["input"]["format"], "solidworks_part");
    assert_eq!(
        report["geometry"],
        serde_json::json!({"bodies": 1, "faces": 1})
    );
    assert_eq!(
        report["conversion"],
        serde_json::json!({"possible": false,
            "reason": "the model has no solids or surfaces SolidCraft can import"})
    );
    assert_eq!(report["mode"], "import");
    // cadmpeg#2608 ignores encoder-generated Keywords, which are not native history.
    assert_eq!(report["verification"]["status"], "not_applicable");
    assert_eq!(
        report["verification"]["reason"],
        "the design carries no feature history"
    );
    assert_eq!(report["history"]["features"], serde_json::json!([]));
    assert!(report["losses"]
        .as_array()
        .unwrap()
        .iter()
        .any(|loss| { loss["code"] == "sldprt/history.summary-ignored" }));
}

#[test]
fn contents_json_lists_bodies_features_and_parameters() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&[
        "contents",
        "--json",
        &fixture("design_sketch_constraints.f3d"),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let report = json_of(&out);
    assert_eq!(report["schema"], "dutchman.contents/1");
    assert_eq!(report["ok"], true);
    assert_eq!(report["bodies"]["count"], 1);
    assert_eq!(report["bodies"]["items"][0]["kind"], "sheet");
    assert_eq!(report["features"]["count"], 1);
    let feature = &report["features"]["items"][0];
    assert_eq!(feature["kind"], "sketch");
    assert_eq!(feature["verdict"], "mapped");
    assert_eq!(feature["suppressed"], false);
    assert_eq!(report["features"]["verdicts"]["mapped"], 1);
    assert_eq!(report["features"]["verdicts"]["not_supported_yet"], 0);
    assert_eq!(report["parameters"]["count"], 2);
    for parameter in report["parameters"]["items"].as_array().unwrap() {
        for key in ["part", "name", "value", "unit", "expression", "feature"] {
            assert!(parameter.get(key).is_some(), "{key}: {parameter}");
        }
    }

    let solidworks = json_of(&dutchman(&[
        "contents",
        "--json",
        &fixture("body_history.sldprt"),
    ]));
    // cadmpeg#2608 does not mistake the encoder's Keywords summary for native features.
    assert_eq!(solidworks["features"]["items"], serde_json::json!([]));
    assert_eq!(solidworks["features"]["count"], 0);

    let text = dutchman(&["contents", &fixture("generated_unit_cube.f3d")]);
    assert_eq!(text.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        stdout.starts_with("Fusion archive (.f3d): 1 body, 0 features, 0 parameters; "),
        "{stdout}"
    );
    assert!(
        stdout.contains("no feature history maps: the design carries no feature history"),
        "{stdout}"
    );
}

#[test]
fn inspect_prints_a_text_summary() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["inspect", &fixture("generated_unit_cube.f3d")]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("Fusion archive (.f3d): 1 body, 6 faces\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("would write: geometry without history"),
        "{stdout}"
    );
}

#[test]
fn formats_markdown_matches_the_formats_page() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["formats", "--markdown"]);
    assert!(out.status.success(), "{out:?}");
    let table = String::from_utf8(out.stdout).unwrap();
    let readme = include_str!("../../../../README.md");
    let generated = readme
        .split_once("<!-- formats: generated from dutchman formats --markdown -->")
        .unwrap()
        .1
        .split_once("<!-- /formats -->")
        .unwrap()
        .0;
    let page = include_str!("../../../../docs/formats.md");
    let block = page
        .split_once("<!-- formats: generated from dutchman formats --markdown -->")
        .unwrap()
        .1
        .split_once("<!-- /formats -->")
        .unwrap()
        .0;
    // Ignore padding, and the FreeCAD row in a build without FreeCAD: the page shows the
    // default build.
    let rows = |text: &str| {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .filter(|line| cfg!(feature = "freecad") || !line.starts_with("| FreeCAD document |"))
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rows(&table),
        rows(generated),
        "Regenerate README.md with dutchman formats --markdown"
    );
    assert_eq!(
        rows(&table),
        rows(block),
        "Update the table in docs/formats.md: dutchman formats --markdown"
    );
}

// Compare the published tables with JSON independently of the Markdown renderer.
#[test]
fn formats_json_matches_readme_and_guide_tables() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["formats", "--json"]);
    assert!(out.status.success(), "{out:?}");
    let report = json_of(&out);
    let mut expected = std::collections::BTreeMap::new();
    for format in report["formats"].as_array().unwrap() {
        let id = format["id"].as_str().unwrap();
        // These pages describe release builds, which include FreeCAD.
        if id == "freecad_document" && !cfg!(feature = "freecad") {
            continue;
        }
        let name = if id == "unclassified_part" {
            "Unidentified part (Creo or NX)"
        } else {
            format["name"].as_str().unwrap().split(" (").next().unwrap()
        };
        // The table lists the files named in the format's display name, as `formats --markdown`
        // writes it; an alternate spelling such as `.onshapebundle` is still read.
        let extensions = format["name"]
            .as_str()
            .unwrap()
            .split_once(" (")
            .map_or("", |(_, files)| files.trim_end_matches(')'))
            .split(", ")
            .filter(|file| !file.is_empty())
            .map(|file| format!("`{file}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let reads = if id == "iges" {
            "recognized, not converted"
        } else {
            format["words"].as_str().unwrap()
        };
        let converts = if id == "iges" {
            "import it in SolidCraft directly (File > Import)"
        } else if format["status"] == "not_supported" && id != "module_board" {
            "not yet"
        } else {
            format["converts"].as_str().unwrap()
        };
        assert!(expected
            .insert(
                name.to_owned(),
                (extensions, reads.to_lowercase(), converts.to_lowercase()),
            )
            .is_none());
    }
    for (path, page) in [
        ("README.md", include_str!("../../../../README.md")),
        ("docs/guide.md", include_str!("../../../../docs/guide.md")),
    ] {
        let table = page
            .split_once("<!-- formats: generated from dutchman formats --markdown -->")
            .unwrap_or_else(|| panic!("{path}: missing formats table"))
            .1
            .split_once("<!-- /formats -->")
            .unwrap_or_else(|| panic!("{path}: missing formats table end"))
            .0;
        let mut actual = std::collections::BTreeMap::new();
        for line in table.lines().filter(|line| line.starts_with("| ")) {
            let cells: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
            assert_eq!(cells.len(), 5, "{path}: malformed row: {line}");
            let name = cells[0];
            if name == "Format" || (name == "FreeCAD document" && !cfg!(feature = "freecad")) {
                continue;
            }
            assert!(
                actual
                    .insert(
                        name.to_owned(),
                        (
                            cells[1].to_owned(),
                            cells[2].to_lowercase(),
                            cells[4].to_lowercase(),
                        ),
                    )
                    .is_none(),
                "{path}: duplicate format: {name}"
            );
        }
        // The circuit board row lists the extensions of the bundled electronics module; a build
        // without the module reports only the ones Dutchman recognizes itself, so require
        // those to be in the documented list rather than equal to it.
        if let (Some(documented), Some(reported)) = (
            actual.get_mut("Circuit board"),
            expected.get("Circuit board"),
        ) {
            for extension in reported.0.split(", ") {
                assert!(
                    documented.0.split(", ").any(|listed| listed == extension),
                    "{path}: circuit board extension {extension} missing from the table"
                );
            }
            documented.0.clone_from(&reported.0);
        }
        assert_eq!(
            actual, expected,
            "{path}: update formats, extensions, and conversion words from dutchman formats --json"
        );
    }
}

#[test]
fn formats_describes_the_included_board_module() {
    let _integration_test = crate::parallel_test();
    for option in [None, Some("--json"), Some("--markdown")] {
        let mut args = vec!["formats"];
        args.extend(option);
        let out = dutchman(&args);
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).unwrap();
        for expected in [
            ".PcbDoc",
            ".PrjPcb",
            ".kicad_pcb",
            "bundled with the app and command-line packages",
            "KiCad 9 and 10",
            "20241229",
        ] {
            assert!(text.contains(expected), "missing {expected}: {text}");
        }
        assert!(!text.contains("installed separately"));
    }
}

// The golden records the default build, including FreeCAD support.
#[cfg(feature = "freecad")]
#[test]
fn formats_json_matches_golden() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["formats", "--json"]);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    // The circuit-board and FreeCAD rows follow optional build features (docs/json.md,
    // "Fields that vary by build"), so their status and wording are left out of the golden.
    let mut report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    for row in report["formats"].as_array_mut().unwrap() {
        if matches!(
            row["id"].as_str(),
            Some("module_board" | "freecad_document")
        ) {
            row["status"] = "varies by build".into();
            row["converts"] = "varies by build".into();
        }
    }
    let actual = serde_json::to_string_pretty(&report).unwrap() + "\n";
    let golden =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/formats.golden.json");
    if std::env::var_os("DUTCHMAN_UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden, &actual).unwrap();
    }
    let expected = std::fs::read_to_string(&golden).unwrap_or_else(|error| {
        panic!(
            "Read {}: {error}. Refresh with DUTCHMAN_UPDATE_GOLDEN=1.\nActual output:\n{actual}",
            golden.display()
        )
    });
    assert_eq!(
        actual, expected,
        "Refresh with DUTCHMAN_UPDATE_GOLDEN=1 cargo test -p dutchman --test all cli::formats_json_matches_golden"
    );
}

#[test]
fn formats_lists_what_converts() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["formats", "--json"]);
    assert_eq!(out.status.code(), Some(0));
    let report = json_of(&out);
    assert_eq!(report["schema"], "dutchman.formats/1");
    let fusion = report["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "fusion_archive")
        .unwrap();
    assert_eq!(fusion["status"], "converts");
    assert_eq!(fusion["level"], "L5");
    let unclassified = report["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "unclassified_part")
        .unwrap();
    assert_eq!(unclassified.get("level"), Some(&serde_json::Value::Null));
    assert_eq!(fusion["extension"], "f3d");
    let solidworks = report["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "solidworks_part")
        .unwrap();
    assert_eq!(solidworks["status"], "converts");
    let assembly = report["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "solidworks_assembly")
        .unwrap();
    assert_eq!(assembly["status"], "converts");
    assert_eq!(assembly["words"], "reads geometry");
    assert!(assembly["converts"]
        .as_str()
        .unwrap()
        .contains("sub-assemblies"));

    let iges = report["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "iges")
        .unwrap();
    assert_eq!(iges["status"], "not_supported");
    assert_eq!(iges["words"], "open it in SolidCraft directly");
    assert_eq!(
        iges["converts"],
        "SolidCraft imports IGES itself (File > Import)"
    );

    let text = dutchman(&["formats"]);
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(stdout.contains("Inventor assembly (.iam)"), "{stdout}");
    assert!(stdout.contains("IGES (.igs, .iges)  open it in SolidCraft directly  L9  not yet: SolidCraft imports IGES itself (File > Import)"), "{stdout}");
}

#[test]
fn a_multi_document_archive_converts_like_a_fusion_archive() {
    let _integration_test = crate::parallel_test();
    let input = scratch("design.f3z");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    let output = scratch("from_f3z.solidcraft");
    let out = dutchman(&[
        "convert",
        "--json",
        "--no-verify",
        input.to_str().unwrap(),
        output.to_str().unwrap(),
    ]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(json_of(&out)["input"]["format"], "fusion_multi_document");

    let noise = scratch("noise.f3z");
    std::fs::write(&noise, [0xffu8; 512]).unwrap();
    let out = dutchman(&["convert", noise.to_str().unwrap(), output.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read this design"));
}

#[test]
fn folder_outputs_mirror_nested_duplicate_names_and_rerun_in_place() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in");
    let output = dir.path().join("out");
    let folders = ["ProjectA", "ProjectB/nested"];
    for folder in folders {
        std::fs::create_dir_all(input.join(folder)).unwrap();
        std::fs::copy(
            fixture("generated_unit_cube.f3d"),
            input.join(folder).join("part.f3d"),
        )
        .unwrap();
        std::fs::copy(
            fixture("onshape-derived.onshape-bundle"),
            input.join(folder).join("linked.onshape-bundle"),
        )
        .unwrap();
    }
    for command in ["convert-all", "convert"] {
        // Explicit folder outputs are reused. A rerun must use the same paths,
        // even when designs and their companions already exist.
        for _ in 0..2 {
            let mut args = vec![
                command,
                "--json",
                "--no-verify",
                "--replace",
                "--solidcraft-version",
                "0.44.1",
            ];
            args.extend(if command == "convert-all" {
                vec![
                    "--out-dir",
                    output.to_str().unwrap(),
                    input.to_str().unwrap(),
                ]
            } else {
                vec![input.to_str().unwrap(), "-o", output.to_str().unwrap()]
            });
            let result = dutchman(&args);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let report = json_of(&result);
            assert_eq!(report["converted"], 4, "{report}");
            let paths: std::collections::BTreeSet<_> = report["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(|result| PathBuf::from(result["output"]["path"].as_str().unwrap()))
                .collect();
            assert_eq!(
                paths,
                folders
                    .into_iter()
                    .flat_map(|folder| [
                        output.join(folder).join("part.sc"),
                        output.join(folder).join("linked.sc"),
                    ])
                    .collect::<std::collections::BTreeSet<_>>()
            );
            for path in paths {
                assert!(path.is_file());
                assert!(!path.with_file_name("part-2.sc").exists());
            }
            for folder in folders {
                let companions: Vec<_> = std::fs::read_dir(output.join(folder))
                    .unwrap()
                    .map(|entry| entry.unwrap().path())
                    .filter(|path| {
                        path.file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with("derived-")
                    })
                    .collect();
                assert!(!companions.is_empty(), "{folder}");
                for companion in companions {
                    assert!(zip::ZipArchive::new(std::fs::File::open(companion).unwrap()).is_ok());
                }
            }
            assert!(!output.join("part.sc").exists());
        }
    }
    // Without --replace, a rerun still replaces the designs this same folder made, in place.
    let result = dutchman(&[
        "convert-all",
        "--json",
        "--no-verify",
        "--out-dir",
        output.to_str().unwrap(),
        input.to_str().unwrap(),
    ]);
    assert_eq!(json_of(&result)["failed"], 0);
    for folder in folders {
        for name in ["part.sc", "linked.sc"] {
            assert!(output.join(folder).join(name).is_file());
        }
        assert!(!output.join(folder).join("part (2).sc").exists());
        assert!(!output.join(folder).join("linked (2).sc").exists());
    }
}

/// Pin the ordinary batch exit codes documented in docs/guide.md.
#[test]
fn convert_all_exit_code_matrix() {
    let _integration_test = crate::parallel_test();
    for (case, good, bad, skipped, code) in [
        ("all-converted", 2, 0, 0, 0),
        ("some-failed", 1, 1, 0, 1),
        ("all-failed", 0, 2, 0, 1),
        ("empty", 0, 0, 0, 0),
        ("only-skipped", 0, 0, 1, 0),
    ] {
        for json in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let input = root.path().join("input");
            let output = root.path().join("output");
            std::fs::create_dir(&input).unwrap();
            for index in 0..good {
                // Public synthetic cube; provenance is in the core fixtures README.
                std::fs::copy(
                    fixture("generated_unit_cube.f3d"),
                    input.join(format!("cube-{index}.f3d")),
                )
                .unwrap();
            }
            for index in 0..bad {
                std::fs::write(input.join(format!("unreadable-{index}.f3d")), [0xff; 256]).unwrap();
            }
            if skipped > 0 {
                std::fs::write(input.join("notes.txt"), b"Synthetic folder notes").unwrap();
            }
            let mut args = vec![
                "convert-all",
                "--no-verify",
                "--jobs",
                "1",
                "--out-dir",
                output.to_str().unwrap(),
                input.to_str().unwrap(),
            ];
            if json {
                args.push("--json");
            }
            let out = dutchman(&args);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                out.status.code(),
                Some(code),
                "{case}, json={json}: stdout={stdout} stderr={stderr}"
            );
            if json {
                let report = json_of(&out);
                assert_eq!(report["ok"], bad == 0, "{case}: {report}");
                assert_eq!(report["converted"], good, "{case}: {report}");
                assert_eq!(report["failed"], bad, "{case}: {report}");
                assert_eq!(report["skipped"], skipped, "{case}: {report}");
                assert_eq!(report["results"].as_array().unwrap().len(), good + bad);
            }
            for index in 0..good {
                assert!(output.join(format!("cube-{index}.sc")).is_file(), "{case}");
            }
            for index in 0..bad {
                assert!(!output.join(format!("unreadable-{index}.sc")).exists());
            }
        }
    }
}

#[test]
fn convert_all_keeps_flattened_duplicate_names_and_reports_each_output() {
    let _integration_test = crate::parallel_test();
    // Both inputs copy the documented synthetic cadmpeg cube fixture.
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first/part.f3d");
    let second = dir.path().join("second/part.f3d");
    for input in [&first, &second] {
        std::fs::create_dir_all(input.parent().unwrap()).unwrap();
        std::fs::copy(fixture("generated_unit_cube.f3d"), input).unwrap();
    }
    // Explicit file arguments flatten into one folder. Test replacement too: it
    // must never allow one input in the batch to take the other input's slot.
    for replace in [false, true] {
        let out_dir = dir.path().join(if replace { "replace" } else { "keep" });
        let mut args = vec!["convert-all", "--json", "--no-verify", "--jobs", "2"];
        if replace {
            args.push("--replace");
        }
        args.extend([
            "--out-dir",
            out_dir.to_str().unwrap(),
            first.to_str().unwrap(),
            second.to_str().unwrap(),
        ]);
        let out = dutchman(&args);
        let report = json_of(&out);
        assert_eq!(out.status.code(), Some(0), "{report}");
        assert_eq!(report["converted"], 2, "{report}");
        assert_eq!(report["failed"], 0, "{report}");
        let results = report["results"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        for (input, name) in [(&first, "part.sc"), (&second, "part-2.sc")] {
            let output = out_dir.join(name);
            let result = results
                .iter()
                .find(|result| result["input"]["path"] == input.to_str().unwrap())
                .unwrap();
            assert_eq!(result["ok"], true, "{result}");
            assert_eq!(result["output"]["path"], output.to_str().unwrap());
            assert!(output.is_file(), "{name} was not written");
            // Each saved design must belong to its reported source, even though
            // both sources have the same geometry and conversion ran concurrently.
            assert!(dutchman::mark::made_from(&output, input));
        }
    }
}

#[test]
fn convert_all_reports_no_designs_in_empty_or_unsupported_folders() {
    let _integration_test = crate::parallel_test();
    for unsupported in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("input");
        std::fs::create_dir(&input).unwrap();
        if unsupported {
            let nested = input.join("nested");
            std::fs::create_dir(&nested).unwrap();
            std::fs::write(nested.join("notes.txt"), "Synthetic notes, not a design").unwrap();
        }
        let output = root.path().join("output");
        let out = dutchman(&[
            "convert-all",
            "--out-dir",
            output.to_str().unwrap(),
            input.to_str().unwrap(),
        ]);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("No designs were found"), "{text}");
        assert!(text.contains("dutchman formats"), "{text}");
        assert!(text.contains("supported file extensions"), "{text}");
        assert!(text.contains("0 converted, 0 failed"), "{text}");
        if unsupported {
            assert!(text.contains("1 skipped"), "{text}");
        }
    }
}

#[test]
fn convert_all_reports_case_insensitive_output_collisions_on_every_platform() {
    let _integration_test = crate::parallel_test();
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    // Separate folders allow both inputs to exist on case-insensitive filesystems.
    let upper = first.join("A.scad");
    let lower = second.join("a.scad");
    std::fs::write(&upper, "cube([2, 3, 4]);").unwrap();
    std::fs::write(&lower, "cube([5, 6, 7]);").unwrap();
    let out_dir = root.path().join("out");
    let out = dutchman(&[
        "convert-all",
        "--json",
        "--no-verify",
        "--out-dir",
        out_dir.to_str().unwrap(),
        upper.to_str().unwrap(),
        lower.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = json_of(&out);
    assert_eq!(report["converted"], 2);
    assert!(out_dir.join("A.sc").is_file());
    assert!(out_dir.join("a-2.sc").is_file());
    let results = report["results"].as_array().unwrap();
    assert!(results[0]["output"].get("note").is_none());
    assert_eq!(
        results[1]["output"]["requested_path"],
        out_dir.join("a.sc").display().to_string()
    );
    let note = results[1]["output"]["note"].as_str().unwrap();
    assert!(
        note.contains("Another input in this batch claimed"),
        "{note}"
    );
    assert!(note.contains("a-2.sc"), "{note}");
    let log = std::fs::read_to_string(out_dir.join("dutchman.log")).unwrap();
    assert!(log.contains(note), "{log}");
}

#[test]
fn existing_conversion_and_batch_logs_get_numbered_unless_replace_is_requested() {
    let _integration_test = crate::parallel_test();
    for mode in ["single", "batch", "batch-custom"] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("cube.f3d");
        std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
        let output = dir.path().join("out");
        std::fs::create_dir_all(&output).unwrap();
        let stem = if mode == "batch" {
            "dutchman"
        } else {
            "convert"
        };
        let log = output.join(format!("{stem}.log"));
        let second = output.join(format!("{stem} (2).log"));
        let third = output.join(format!("{stem} (3).log"));
        // Stand in for two earlier runs, with distinct bytes to detect any append or overwrite.
        std::fs::write(&log, "earlier run\n").unwrap();
        std::fs::write(&second, "second earlier run\n").unwrap();
        let design = output.join("cube.sc");
        let run = |replace: bool| {
            let mut args = if mode == "single" {
                vec!["convert", input.to_str().unwrap(), design.to_str().unwrap()]
            } else {
                vec![
                    "convert-all",
                    "--jobs",
                    "1",
                    "--out-dir",
                    output.to_str().unwrap(),
                    input.to_str().unwrap(),
                ]
            };
            args.push("--no-verify");
            if mode != "batch" {
                args.extend(["--log", log.to_str().unwrap()]);
            }
            if replace {
                args.push("--replace");
            }
            let result = dutchman(&args);
            assert!(
                result.status.success(),
                "{mode}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        run(false);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "earlier run\n");
        assert_eq!(
            std::fs::read_to_string(&second).unwrap(),
            "second earlier run\n"
        );
        let fresh = std::fs::read_to_string(&third).unwrap();
        assert!(fresh.contains("cube.f3d"), "{mode}: {fresh}");
        assert!(!fresh.contains("earlier run"), "{mode}: {fresh}");
        run(true);
        let replaced = std::fs::read_to_string(&log).unwrap();
        assert!(replaced.contains("cube.f3d"), "{mode}: {replaced}");
        assert!(!replaced.contains("earlier run"), "{mode}: {replaced}");
        assert_eq!(std::fs::read_to_string(&third).unwrap(), fresh);
        assert_eq!(
            std::fs::read_to_string(&second).unwrap(),
            "second earlier run\n"
        );
        assert!(!output.join(format!("{stem} (4).log")).exists());
    }
}

#[test]
fn convert_all_converts_a_folder_and_reports_each_file() {
    let _integration_test = crate::parallel_test();
    let root = std::env::temp_dir().join(format!("dutchman-batch-{}", std::process::id()));
    let project = root.join("project");
    let nested = project.join("parts");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::copy(fixture("generated_unit_cube.f3d"), project.join("cube.f3d")).unwrap();
    std::fs::copy(fixture("synthetic_cube.ipt"), nested.join("block.ipt")).unwrap();
    std::fs::write(nested.join("broken.f3d"), [0xffu8; 256]).unwrap();
    std::fs::write(project.join("notes.txt"), b"not a design").unwrap();
    let out_dir = root.join("out");
    let missing = root.join("missing.f3d");

    let out = dutchman(&[
        "convert-all",
        "--json",
        "--no-verify",
        "--jobs",
        "2",
        "--out-dir",
        out_dir.to_str().unwrap(),
        project.to_str().unwrap(),
        missing.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1), "a failure makes the run fail");
    let report = json_of(&out);
    assert_eq!(report["schema"], "dutchman.convert-all/1");
    assert_eq!(report["ok"], false);
    assert_eq!(report["converted"], 2);
    assert_eq!(report["failed"], 2);
    assert_eq!(report["skipped"], 1, "notes.txt");
    let results = report["results"].as_array().unwrap();
    assert_eq!(
        results.len(),
        4,
        "the text file is not a design and is skipped"
    );
    for result in results {
        assert_eq!(result["schema"], "dutchman.convert/1");
    }
    assert!(out_dir.join("cube.sc").is_file());
    assert!(out_dir.join("parts").join("block.sc").is_file());
    // The whole text report, every loss in full, beside the designs.
    let log = std::fs::read_to_string(out_dir.join("dutchman.log")).unwrap();
    assert_eq!(
        log.lines().next(),
        Some(dutchman::identity::header(&report).as_str())
    );
    for key in ["version", "commit", "solidcraft_target", "os", "arch"] {
        assert!(report.get(key).is_some(), "{key}");
    }
    assert!(
        log.contains("converted") && log.contains("cube.f3d"),
        "{log}"
    );
    assert!(log.contains("missing.f3d: no such file or folder"), "{log}");
    assert!(log.ends_with("2 converted, 2 failed, 1 skipped\n"), "{log}");
    assert!(!out_dir.join("parts").join("broken.sc").exists());

    let text = dutchman(&[
        "convert-all",
        "--quiet",
        "--no-verify",
        "--out-dir",
        out_dir.to_str().unwrap(),
        project.join("cube.f3d").to_str().unwrap(),
    ]);
    assert_eq!(text.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&text.stdout);
    // The notes are in plain words, so the report ends by saying `--verbose` prints them in full.
    assert!(
        stdout.ends_with("1 converted, 0 failed\n(notes are summarized in plain words, repeated ones grouped and long ones shortened; --verbose prints every note in full)\n"),
        "{stdout}"
    );
    // Each converted file's losses are listed beneath it, as `convert` prints them, after the
    // SolidCraft version it targets.
    let lines = without_target_line(&stdout);
    assert_eq!(lines[0], "0 assemblies, 1 part, 0 STEP files");
    let lines = &lines[1..];
    assert_eq!(lines[0], "Fusion .f3d: reads geometry");
    assert!(lines[1].starts_with("converted  "), "{stdout}");
    assert!(
        lines[2..lines.len() - 2]
            .iter()
            .all(|line| line.starts_with("           ")
                && (line.contains(": ") || line.trim().starts_with("Developer details ("))),
        "{stdout}"
    );
    assert!(
        stdout.contains("Degraded: The design's materials and appearances weren't carried over"),
        "{stdout}"
    );

    // A folder with a file Dutchman does not know says so in the counts.
    let text = dutchman(&[
        "convert-all",
        "--quiet",
        "--no-verify",
        "--out-dir",
        out_dir.to_str().unwrap(),
        nested.to_str().unwrap(),
        project
            .join("notes.txt")
            .parent()
            .unwrap()
            .join("cube.f3d")
            .to_str()
            .unwrap(),
    ]);
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        without_notes_hint(&stdout).ends_with("2 converted, 1 failed\n"),
        "{stdout}"
    );
    let text = dutchman(&[
        "convert-all",
        "--quiet",
        "--no-verify",
        "--out-dir",
        out_dir.to_str().unwrap(),
        project.to_str().unwrap(),
    ]);
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        without_notes_hint(&stdout)
            .ends_with("2 converted, 1 failed, 1 skipped (not in a format Dutchman knows)\n"),
        "{stdout}"
    );
}

#[test]
fn convert_all_preserves_report_paths_as_supplied() {
    let _integration_test = crate::parallel_test();
    for absolute_input in [false, true] {
        for absolute_output in [false, true] {
            for json in [false, true] {
                let root = tempfile::tempdir().unwrap();
                let input_folder = PathBuf::from("batch café");
                let relative_input = input_folder.join("pièces détachées").join("unit cube.f3d");
                let relative_output_folder = PathBuf::from("sortie été");
                let relative_output = relative_output_folder
                    .join("pièces détachées")
                    .join("unit cube.sc");
                std::fs::create_dir_all(root.path().join(relative_input.parent().unwrap()))
                    .unwrap();
                std::fs::copy(
                    fixture("generated_unit_cube.f3d"),
                    root.path().join(&relative_input),
                )
                .unwrap();
                let supplied_input = if absolute_input {
                    root.path().join(&input_folder)
                } else {
                    input_folder
                };
                let supplied_output = if absolute_output {
                    root.path().join(&relative_output_folder)
                } else {
                    relative_output_folder
                };
                let expected_input = if absolute_input {
                    root.path().join(&relative_input)
                } else {
                    relative_input
                };
                let expected_output = if absolute_output {
                    root.path().join(&relative_output)
                } else {
                    relative_output.clone()
                };
                let mut command = Command::new(env!("CARGO_BIN_EXE_dutchman"));
                command
                    .current_dir(root.path())
                    .env("DUTCHMAN_NO_TRASH", "1")
                    .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none")
                    .args(["convert-all", "--quiet", "--no-verify", "--out-dir"])
                    .arg(&supplied_output)
                    .arg(&supplied_input);
                if json {
                    command.arg("--json");
                }
                let out = command.test_output().unwrap();
                assert!(out.status.success(), "{out:?}");
                assert!(root.path().join(&relative_output).is_file());
                let expected_line = format!(
                    "converted  {} -> {} (",
                    expected_input.display(),
                    expected_output.display()
                );
                if json {
                    let report = json_of(&out);
                    assert_eq!(report["converted"], 1);
                    assert_eq!(
                        report["results"][0]["input"]["path"],
                        expected_input.to_str().unwrap()
                    );
                    assert_eq!(
                        report["results"][0]["output"]["path"],
                        expected_output.to_str().unwrap()
                    );
                } else {
                    let stdout = String::from_utf8(out.stdout).unwrap();
                    assert!(
                        stdout.lines().any(|line| line.starts_with(&expected_line)),
                        "{stdout}"
                    );
                }
                let log = std::fs::read_to_string(
                    root.path().join(&supplied_output).join("dutchman.log"),
                )
                .unwrap();
                assert!(
                    log.lines().any(|line| line.starts_with(&expected_line)),
                    "{log}"
                );
            }
        }
    }
}

#[test]
fn convert_says_what_it_wrote_and_cuts_long_notes_short() {
    let _integration_test = crate::parallel_test();
    let output = scratch("plain.solidcraft");
    let cube = fixture("solidworks_cube.sldprt");
    let out = dutchman(&[
        "convert",
        "--quiet",
        "--no-verify",
        &cube,
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        without_target_line(&stdout).join("\n"),
        format!(
            "SolidWorks .sldprt: reads geometry\nconverted  {cube} -> {} (geometry without history)",
            output.display()
        )
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    // Records STEP has no place for change nothing the person sees: they wait for --verbose.
    assert!(!stderr.contains("step/native."), "{stderr}");
    assert!(!stderr.contains("export/native."), "{stderr}");
    assert!(!stderr.contains("source-native records"), "{stderr}");
    // The summary reader that produced this diagnostic no longer participates
    // in conversion. Exercise the public note renderer with explicit report
    // data so truncation and verbose coverage do not depend on that path.
    let mut notes = dutchman_core::Report::default();
    notes.push(
        dutchman_core::Severity::Info,
        "sldprt/history.summary-ignored",
        concat!(
            "This source carries no declaration, so no declared identity was verified. ",
            "Agreement is consistency, not a declaration. ",
            "cadmpeg wrote that member, and no SolidWorks part holds it"
        ),
    );
    let losses = dutchman::json::losses(&notes);
    let note = &losses[0];
    assert!(dutchman::json::loss_lines(losses.as_array().unwrap(), false).is_empty());
    assert!(dutchman::json::developer_detail(note));
    assert!(dutchman::json::CUT_NOTE.ends_with("--verbose prints every note in full"));
    let (verbose, cut) = dutchman::json::loss_line(note, true);
    assert!(!cut);
    let stderr = format!("{verbose}\n");
    assert!(
        stderr.contains("Agreement is consistency, not a declaration."),
        "{stderr}"
    );
    assert!(
        stderr.contains("sldprt/history.summary-ignored"),
        "{stderr}"
    );
    assert!(
        stderr.contains("cadmpeg wrote that member, and no SolidWorks part holds it"),
        "{stderr}"
    );
    assert!(!stderr.contains("--verbose prints"), "{stderr}");
    // Keep the end-to-end verbose invocation as well: it must not suggest the
    // very option that was already passed.
    let out = dutchman(&[
        "convert",
        "--no-verify",
        "--verbose",
        &cube,
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("--verbose prints"));
}

#[cfg(unix)]
#[test]
fn replacing_a_readonly_output_still_succeeds() {
    let _integration_test = crate::parallel_test();
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("readonly.sc");
    std::fs::write(&output, b"SENTINEL").unwrap();
    std::fs::set_permissions(&output, std::fs::Permissions::from_mode(0o444)).unwrap();
    let cube = fixture("synthetic_cube.ipt");
    let out = dutchman(&[
        "convert",
        "--no-verify",
        &cube,
        output.to_str().unwrap(),
        "--replace",
    ]);
    assert!(out.status.success(), "{out:?}");
    assert!(std::fs::read(&output).unwrap().starts_with(b"PK"));
    assert_eq!(
        std::fs::metadata(&output).unwrap().permissions().mode() & 0o777,
        0o444
    );
    std::fs::set_permissions(&output, std::fs::Permissions::from_mode(0o644)).unwrap();
}

#[test]
fn an_existing_design_is_never_replaced() {
    let _integration_test = crate::parallel_test();
    let dir = std::env::temp_dir().join(format!("dutchman-noclobber-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let output = dir.join("cube.sc");
    std::fs::write(&output, b"SENTINEL").unwrap();
    std::fs::write(dir.join("cube.report.json"), b"MINE").unwrap();
    let cube = fixture("synthetic_cube.ipt");

    // An existing file at an explicit output stays: the design gets the next free name.
    let out = dutchman(&[
        "convert",
        "--no-verify",
        "--json",
        &cube,
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let report = json_of(&out);
    assert_eq!(
        report["output"]["path"].as_str().unwrap(),
        dir.join("cube (2).sc").to_str().unwrap()
    );
    assert_eq!(std::fs::read(&output).unwrap(), b"SENTINEL");
    assert_eq!(
        std::fs::read(dir.join("cube.report.json")).unwrap(),
        b"MINE"
    );
    assert!(std::fs::read(dir.join("cube (2).sc"))
        .unwrap()
        .starts_with(b"PK"));

    // The design Dutchman made from this file, untouched since, is replaced as a normal
    // re-convert: no (3) piles up, and the old one is kept beside it (never destroyed).
    let first = std::fs::read(dir.join("cube (2).sc")).unwrap();
    let out = dutchman(&["convert", "--no-verify", &cube, output.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert!(!dir.join("cube (3).sc").exists());
    assert!(dir.join("cube (2).sc").is_file());
    assert_eq!(std::fs::read(&output).unwrap(), b"SENTINEL");
    assert!(
        std::fs::read_dir(&dir).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("cube (2).replaced-")),
        "the replaced design is kept"
    );
    let _ = first;

    // `--no-clobber` is what happens anyway.
    let out = dutchman(&[
        "convert",
        "--no-verify",
        "--no-clobber",
        &cube,
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert!(!dir.join("cube (3).sc").exists());
    assert_eq!(std::fs::read(&output).unwrap(), b"SENTINEL");

    // A design made from another file is never taken for this one's: it is numbered past.
    let other = fixture("generated_unit_cube.f3d");
    let out = dutchman(&[
        "convert",
        "--no-verify",
        &other,
        dir.join("cube (2).sc").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert!(dir.join("cube (2) (2).sc").is_file());

    // A design saved by hand after Dutchman wrote it is not Dutchman's to replace.
    // (A file with no mark, such as an older Dutchman's, is the same case: see the mark tests.)
    // Only `--replace` replaces.
    let out = dutchman(&[
        "convert",
        "--no-verify",
        "--replace",
        &cube,
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert_ne!(std::fs::read(&output).unwrap(), b"SENTINEL");
    assert!(!dir.join("cube (3).sc").exists());
    let help = dutchman(&["convert", "--help"]);
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(help.contains("--replace"), "{help}");
    assert!(!help.contains("--no-clobber"), "{help}");

    // convert-all keeps the design that is there, and converts both files beside it.
    let out_dir = dir.join("all");
    std::fs::create_dir_all(&out_dir).unwrap();
    std::fs::write(out_dir.join("synthetic_cube.sc"), b"SENTINEL").unwrap();
    std::fs::write(out_dir.join("synthetic_cube.report.json"), b"MINE").unwrap();
    let run_all = |extra: &[&str]| {
        let mut args = vec!["convert-all", "--json", "--no-verify"];
        args.extend(extra);
        let out_dir = out_dir.to_str().unwrap().to_owned();
        let cube = cube.clone();
        let unit = fixture("generated_unit_cube.f3d");
        let out = dutchman(
            &args
                .into_iter()
                .chain(["--out-dir", out_dir.as_str(), cube.as_str(), unit.as_str()])
                .collect::<Vec<_>>(),
        );
        json_of(&out)
    };
    let report = run_all(&[]);
    assert_eq!(report["converted"], 2, "{report}");
    assert_eq!(report["failed"], 0, "{report}");
    assert_eq!(
        std::fs::read(out_dir.join("synthetic_cube.sc")).unwrap(),
        b"SENTINEL"
    );
    assert_eq!(
        std::fs::read(out_dir.join("synthetic_cube.report.json")).unwrap(),
        b"MINE"
    );
    assert!(out_dir.join("synthetic_cube (2).sc").is_file());
    assert!(out_dir.join("generated_unit_cube.sc").is_file());

    // Running it again replaces what the first run made from the same files, and still keeps
    // the file that was there.
    let report = run_all(&[]);
    assert_eq!(report["failed"], 0, "{report}");
    assert!(out_dir.join("synthetic_cube (2).sc").is_file());
    assert!(!out_dir.join("synthetic_cube (3).sc").exists());
    assert!(!out_dir.join("generated_unit_cube (2).sc").exists());
    assert_eq!(
        std::fs::read(out_dir.join("synthetic_cube.sc")).unwrap(),
        b"SENTINEL"
    );
    assert!(out_dir.join("generated_unit_cube.sc").is_file());

    // `--replace` replaces what is at the planned names, and writes nothing new.
    let report = run_all(&["--replace"]);
    assert_eq!(report["failed"], 0, "{report}");
    assert_ne!(
        std::fs::read(out_dir.join("synthetic_cube.sc")).unwrap(),
        b"SENTINEL"
    );
    assert!(!out_dir.join("synthetic_cube (4).sc").exists());
}

/// A library whose folder, files and parts carry names that must not reach a shared report.
fn private_library(root: &std::path::Path) -> PathBuf {
    let library = root.join("AcmeClient_Confidential");
    let nested = library.join("Prototype_Gearbox_X93");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::copy(
        fixture("generated_unit_cube.f3d"),
        library.join("Housing_Rev7_Secret.f3d"),
    )
    .unwrap();
    std::fs::copy(
        fixture("synthetic_cube.ipt"),
        nested.join("Bracket_K42.ipt"),
    )
    .unwrap();
    std::fs::write(nested.join("Broken_Widget_Q8.f3d"), [0xffu8; 256]).unwrap();
    std::fs::write(library.join("pricing_notes.txt"), b"not a design").unwrap();
    library
}

#[test]
fn the_anonymous_report_names_no_file_and_matches_its_ids_to_the_files() {
    let _integration_test = crate::parallel_test();
    let root = std::env::temp_dir().join(format!("dutchman-anon-{}", std::process::id()));
    let library = private_library(&root);
    let out_dir = root.join("Converted_For_AcmeClient");
    let anon = root.join("report-anon.json");
    let key = root.join("report-key.json");
    let missing = library.join("Missing_Part_Z5.f3d");

    let out = dutchman(&[
        "convert-all",
        "--no-verify",
        "--out-dir",
        out_dir.to_str().unwrap(),
        "--report-anon",
        anon.to_str().unwrap(),
        "--report-key",
        key.to_str().unwrap(),
        library.to_str().unwrap(),
        missing.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    let salt = stderr
        .split("the salt ")
        .nth(1)
        .and_then(|rest| rest.get(..32))
        .unwrap()
        .to_owned();

    let text = std::fs::read_to_string(&anon).unwrap();
    for secret in [
        root.to_str().unwrap(),
        "AcmeClient",
        "Confidential",
        "Prototype_Gearbox",
        "Gearbox",
        "Housing_Rev7",
        "Secret",
        "Bracket_K42",
        "Broken_Widget",
        "Missing_Part",
        "pricing",
        "Converted_For",
        &salt,
    ] {
        assert!(
            !text.contains(secret),
            "the anonymized report contains a name or the salt"
        );
    }
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["schema"], "dutchman.report-anon/1");
    assert_eq!(report["totals"]["files"], 4);
    assert_eq!(report["totals"]["converted"], 2);
    assert_eq!(report["totals"]["failed"], 2);
    assert_eq!(report["totals"]["skipped"], 1);
    assert_eq!(report["skipped_by_extension"]["txt"], 1);
    assert_eq!(report["formats"]["fusion_archive"]["files"], 3);
    assert_eq!(report["formats"]["inventor_part"]["converted"], 1);
    assert_eq!(report["stages"]["decode"]["failed"], 1, "{report}");
    assert_eq!(report["stages"]["input"]["failed"], 1, "{report}");
    assert!(report["versions"]["dutchman"].is_string());
    assert!(report["versions"]["cadmpeg"]
        .as_str()
        .unwrap()
        .starts_with("0."));
    assert_eq!(
        report["timing"]["count"], 3,
        "the missing file was never timed"
    );
    assert!(report["losses"]
        .as_array()
        .unwrap()
        .iter()
        .any(|loss| loss["code"] == "f3d/material.not-transferred" && loss["stage"] == "decode"));

    // The key, kept by whoever ran the batch, says which file each id is; the same salt
    // gives the same ids again.
    let key: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&key).unwrap()).unwrap();
    assert_eq!(key["salt"], salt.as_str());
    let failed = report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|error| error["stage"] == "decode")
        .unwrap();
    let id = failed["file_ids"][0].as_str().unwrap();
    assert!(key["files"][id]
        .as_str()
        .unwrap()
        .ends_with("Broken_Widget_Q8.f3d"));
    let again = root.join("again.json");
    dutchman(&[
        "convert-all",
        "--no-verify",
        "--out-dir",
        out_dir.to_str().unwrap(),
        "--report-anon",
        again.to_str().unwrap(),
        "--report-salt",
        &salt,
        library.to_str().unwrap(),
    ]);
    let again = std::fs::read_to_string(&again).unwrap();
    assert!(again.contains(id), "{again}");
}

#[test]
fn a_journal_lets_a_stopped_run_carry_on_without_converting_files_again() {
    let _integration_test = crate::parallel_test();
    let root = std::env::temp_dir().join(format!("dutchman-journal-{}", std::process::id()));
    let library = private_library(&root);
    let out_dir = root.join("out");
    let journal = root.join("journal.jsonl");
    let run = || {
        json_of(&dutchman(&[
            "convert-all",
            "--json",
            "--no-verify",
            "--out-dir",
            out_dir.to_str().unwrap(),
            "--journal",
            journal.to_str().unwrap(),
            library.to_str().unwrap(),
        ]))
    };
    let first = run();
    assert_eq!(first["resumed"], 0);
    assert_eq!(first["converted"], 2);
    assert_eq!(
        std::fs::read_to_string(&journal).unwrap().lines().count(),
        3
    );
    let second = run();
    assert_eq!(second["resumed"], 3, "{second}");
    assert_eq!(second["converted"], 2);
    assert_eq!(second["failed"], 1);

    // A design removed since is made again; a changed file is converted again.
    std::fs::remove_file(out_dir.join("Housing_Rev7_Secret.sc")).unwrap();
    let third = run();
    assert_eq!(third["resumed"], 2, "{third}");
    assert!(out_dir.join("Housing_Rev7_Secret.sc").is_file());
}

#[cfg(debug_assertions)]
#[test]
fn a_complete_worker_report_survives_a_nonzero_exit() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .env("DUTCHMAN_TEST_EXIT_AFTER_REPORT", "1")
        .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none")
        .args(["convert-all", "--json", "--no-verify", "--out-dir"])
        .arg(dir.path())
        .arg(fixture("generated_unit_cube.f3d"))
        .test_output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let report = json_of(&out);
    assert_eq!(report["converted"], 1, "{report}");
    assert_eq!(report["failed"], 0, "{report}");
    assert_eq!(report["results"][0]["ok"], true, "{report}");
}

#[cfg(debug_assertions)]
#[test]
fn an_aborted_worker_fails_one_file_and_the_batch_carries_on() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.f3d");
    let next = dir.path().join("next.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &first).unwrap();
    std::fs::copy(fixture("generated_unit_cube.f3d"), &next).unwrap();
    let output = dir.path().join("out");
    let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .env("DUTCHMAN_TEST_ABORT_WORKER", &first)
        .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none")
        .args([
            "convert-all",
            "--json",
            "--no-verify",
            "--jobs",
            "1",
            "--out-dir",
        ])
        .arg(&output)
        .arg(&first)
        .arg(&next)
        .test_output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let report = json_of(&out);
    assert_eq!(report["failed"], 1, "{report}");
    assert_eq!(report["converted"], 1, "{report}");
    let results = report["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["ok"], false);
    assert_eq!(results[0]["error"]["kind"], "worker_exit");
    assert!(results[0]["error"]["message"]
        .as_str()
        .unwrap()
        .starts_with("the converter stopped unexpectedly; try --max-memory or report it"));
    assert_eq!(results[1]["ok"], true, "{report}");
    assert!(output.join("next.sc").is_file());
}

#[test]
fn a_journal_converts_an_input_again_when_its_size_or_modified_time_changed() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let source = std::fs::read(fixture("synthetic_cube.ipt")).unwrap();
    let inputs = dir.path().join("in");
    std::fs::create_dir_all(&inputs).unwrap();
    for name in ["same", "touched", "grown"] {
        std::fs::write(inputs.join(format!("{name}.ipt")), &source).unwrap();
    }
    let out_dir = dir.path().join("out");
    let journal = dir.path().join("journal.jsonl");
    let run = || {
        json_of(&dutchman(&[
            "convert-all",
            "--json",
            "--no-verify",
            "--no-memory-check",
            "--out-dir",
            out_dir.to_str().unwrap(),
            "--journal",
            journal.to_str().unwrap(),
            inputs.to_str().unwrap(),
        ]))
    };
    let first = run();
    assert_eq!(first["resumed"], 0, "{first}");
    assert_eq!(first["converted"], 3, "{first}");
    let lines = |path: &std::path::Path| std::fs::read_to_string(path).unwrap().lines().count();
    assert_eq!(lines(&journal), 3);

    // Nothing changed: every file comes from the journal.
    let second = run();
    assert_eq!(second["resumed"], 3, "{second}");
    assert_eq!(lines(&journal), 3, "resumed files are not recorded again");

    // Same size, later modification time: converted again.
    let touched = std::fs::OpenOptions::new()
        .write(true)
        .open(inputs.join("touched.ipt"))
        .unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    touched.set_modified(later).unwrap();
    drop(touched);
    let third = run();
    assert_eq!(
        third["resumed"], 2,
        "a changed time must reconvert: {third}"
    );
    assert_eq!(lines(&journal), 4);

    // Different size: converted again, whatever its time.
    let mut grown = source.clone();
    grown.extend_from_slice(&[0; 16]);
    std::fs::write(inputs.join("grown.ipt"), grown).unwrap();
    let fourth = run();
    assert_eq!(
        fourth["resumed"], 2,
        "a changed size must reconvert: {fourth}"
    );
    assert_eq!(lines(&journal), 5);

    // Unchanged again: all three are skipped.
    let fifth = run();
    assert_eq!(fifth["resumed"], 3, "{fifth}");
    assert_eq!(lines(&journal), 5);
}

#[test]
fn a_file_over_its_time_or_memory_is_stopped_and_the_batch_carries_on() {
    let _integration_test = crate::parallel_test();
    let root = std::env::temp_dir().join(format!("dutchman-limits-{}", std::process::id()));
    let library = private_library(&root);
    let out = dutchman(&[
        "convert-all",
        "--json",
        "--no-verify",
        "--max-memory",
        "1",
        "--out-dir",
        root.join("out").to_str().unwrap(),
        library.to_str().unwrap(),
    ]);
    let report = json_of(&out);
    // Every file still has a report: a converter stopped for its memory fails alone.
    assert_eq!(report["results"].as_array().unwrap().len(), 3, "{report}");
    for result in report["results"].as_array().unwrap() {
        if let Some(message) = result["error"]["message"].as_str() {
            if message.starts_with("stopped when it held") {
                assert_ne!(result["error"]["stage"], serde_json::Value::Null);
            }
        }
    }
}

#[cfg(feature = "freecad")]
#[test]
fn a_freecad_document_converts() {
    let _integration_test = crate::parallel_test();
    let out_dir = tempfile::tempdir().unwrap();
    let output = out_dir.path().join("product.solidcraft");
    let out = dutchman(&[
        "convert",
        "--json",
        "--no-verify",
        &fixture("core_design_product.FCStd"),
        output.to_str().unwrap(),
    ]);
    let report = json_of(&out);
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(report["input"]["format"], "freecad_document");
    assert!(output.is_file());
    let formats = json_of(&dutchman(&["formats", "--json"]));
    let freecad = formats["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "freecad_document")
        .unwrap();
    assert_eq!(freecad["status"], "converts");
}

#[cfg(feature = "freecad")]
#[test]
fn a_freecad_file_with_errors_of_its_own_says_so_apart_from_conversion_notes() {
    let _integration_test = crate::parallel_test();
    let out_dir = tempfile::tempdir().unwrap();
    let output = out_dir.path().join("broken.solidcraft");
    let out = dutchman(&[
        "convert",
        "--json",
        "--no-verify",
        &fixture("freecad_preexisting_error.FCStd"),
        output.to_str().unwrap(),
    ]);
    let report = json_of(&out);
    let errors = &report["source_errors"];
    assert_eq!(errors["program"], "FreeCAD", "{report}");
    assert_eq!(errors["count"], 1);
    assert_eq!(errors["features"][0]["name"], "Fillet");
    assert_eq!(errors["features"][0]["label"], "Edge rounding");
    assert_eq!(errors["features"][0]["error"], "BRep_API: command not done");
    assert_eq!(
        errors["message"],
        "This file already had errors in FreeCAD before converting: Edge rounding (fix them in \
         FreeCAD for a full conversion)."
    );
    // A file without them has no such field.
    let clean = json_of(&dutchman(&[
        "convert",
        "--json",
        "--no-verify",
        &fixture("core_design_product.FCStd"),
        out_dir.path().join("clean.solidcraft").to_str().unwrap(),
    ]));
    assert!(clean.get("source_errors").is_none(), "{clean}");
}

#[cfg(not(feature = "freecad"))]
#[test]
fn a_build_without_freecad_says_where_freecad_files_convert() {
    let _integration_test = crate::parallel_test();
    let out_dir = tempfile::tempdir().unwrap();
    let output = out_dir.path().join("product.solidcraft");
    let out = dutchman(&[
        "convert",
        "--json",
        &fixture("core_design_product.FCStd"),
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    let report = json_of(&out);
    assert_eq!(
        report["error"]["message"],
        "FreeCAD documents need a build with FreeCAD support (the `freecad` feature); \
         Dutchman's release builds convert them: https://dutchmancad.xyz/download"
    );
    assert_eq!(report["error"]["upstream"], serde_json::Value::Null);
    assert!(!output.exists());
    let text = String::from_utf8(dutchman(&["formats"]).stdout).unwrap();
    let line = text.lines().find(|l| l.starts_with("FreeCAD")).unwrap();
    assert!(
        line.contains("not yet") && line.contains("left out of this build"),
        "{line}"
    );
}

#[cfg(not(feature = "freecad"))]
#[test]
fn a_build_without_freecad_explains_the_requirement_on_stderr() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("product.solidcraft");
    let out = dutchman(&[
        "convert",
        &fixture("core_design_product.FCStd"),
        output.to_str().unwrap(),
    ]);
    // A conversion refusal uses exit 1, as documented in docs/freecad.md.
    assert_eq!(out.status.code(), Some(1));
    let message = String::from_utf8(out.stderr).unwrap();
    assert!(
        message.contains("FreeCAD documents need a build with FreeCAD support"),
        "{message}"
    );
    assert!(
        message.contains("https://dutchmancad.xyz/download"),
        "{message}"
    );
    assert!(!output.exists());
}

#[test]
fn freecad_macro_output_is_available_without_freecad_input_support() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/generated_unit_cube.f3d");
    let output = dir.path().join("out.FCMacro");
    let result = dutchman(&[
        "convert",
        input.to_str().unwrap(),
        "--to",
        "freecad",
        "-o",
        output.to_str().unwrap(),
        "--json",
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["output"]["format"], "freecad-macro/1");
    let script = std::fs::read_to_string(output).unwrap();
    assert!(script.contains("original_step("));
    assert!(script.contains("ISO-10303-21"));
}

#[test]
fn unknown_tool_explains_where_to_install_it() {
    let _integration_test = crate::parallel_test();
    let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .arg("unknown-tool-for-test")
        .env("PATH", "")
        .test_output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "dutchman: `dutchman unknown-tool-for-test` is not installed; get it at https://github.com/dutchman-cad/unknown-tool-for-test\n");
}

#[test]
fn builtin_typos_keep_clap_suggestions() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["conver"]);
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("similar subcommand"), "{text}");
    assert!(text.contains("convert"), "{text}");
    assert!(text.contains("--help"), "{text}");
}

#[test]
fn mistyped_options_get_a_suggestion_and_point_to_help() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["convert", "part.f3d", "--outptu", "part.sc"]);
    assert_eq!(out.status.code(), Some(2));
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("similar argument"), "{text}");
    assert!(text.contains("--output"), "{text}");
    assert!(text.contains("--help"), "{text}");
}

#[cfg(unix)]
mod external_tools {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    fn script(dir: &std::path::Path, name: &str, body: &str) {
        let path = dir.join(format!("dutchman-{name}"));
        executable(&path, |file| {
            write!(file, "#!/bin/sh\n{body}\n").unwrap();
        });
    }

    fn executable(path: &std::path::Path, write: impl FnOnce(&mut std::fs::File)) {
        let _guard = EXECUTABLE_PUBLICATION.lock().unwrap();
        let mut temporary = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
        write(temporary.as_file_mut());
        temporary.as_file().sync_all().unwrap();
        // Close the writer before chmod and rename. Publication alone cannot prevent
        // inherited writers; the lock also excludes forks until the writer is closed.
        let temporary = temporary.into_temp_path();
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&temporary, path).unwrap();
    }

    #[test]
    fn memory_limits_skip_saved_design_checks_and_forcing_really_checks() {
        let _integration_test = crate::parallel_test();
        let _integration_test = crate::parallel_test();
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("solidcraft-cli");
        let marker = dir.path().join("replay-called");
        executable(&cli, |file| {
            file.write_all(
                br#"#!/bin/sh
if [ "$1" = "--version" ]; then
    printf 'solidcraft-cli 0.53.2\n'
    exit 0
fi
case "$*" in *"saved design"*) printf 'replay\n' >> "$DUTCHMAN_TEST_REPLAY_MARKER";; esac
exit 1
"#,
            )
            .unwrap();
        });
        let input = memory_budget_cube(dir.path());
        let (memory, _) = memory_between_conversion_and_check(&input);
        let output = dir.path().join("cube.sc");
        let args = [
            "convert",
            &input,
            "-o",
            output.to_str().unwrap(),
            "--solidcraft-version",
            "0.53.2",
            "--json",
        ];
        // Preflight fits while the calibrated check does not.
        let env = [
            ("DUTCHMAN_TEST_MEMORY", memory.as_str()),
            ("SOLIDCRAFT_CLI", cli.to_str().unwrap()),
            ("DUTCHMAN_TEST_REPLAY_MARKER", marker.to_str().unwrap()),
        ];
        let skipped = dutchman_with(&args, &env);
        assert!(skipped.status.success());
        assert!(json_of(&skipped)["history_check_skipped"].is_object());
        assert!(!marker.exists());
        // The old 3.15x resident-set reserve falsely skipped this case. A check
        // that fits its metadata-based allowance must actually launch replay.
        let ample = [
            ("DUTCHMAN_TEST_MEMORY", "14500000000,15600000000"),
            ("SOLIDCRAFT_CLI", cli.to_str().unwrap()),
            ("DUTCHMAN_TEST_REPLAY_MARKER", marker.to_str().unwrap()),
        ];
        let checked_by_default = dutchman_with(&args, &ample);
        assert!(checked_by_default.status.success());
        assert!(json_of(&checked_by_default)
            .get("history_check_skipped")
            .is_none());
        assert!(marker.exists());
        std::fs::remove_file(&marker).unwrap();
        let mut forced = args.to_vec();
        forced.push("--no-memory-check");
        let checked = dutchman_with(&forced, &env);
        assert!(checked.status.success());
        assert!(json_of(&checked).get("history_check_skipped").is_none());
        assert!(marker.exists());
        std::fs::remove_file(&marker).unwrap();
        forced.push("--no-verify");
        assert!(dutchman_with(&forced, &env).status.success());
        assert!(!marker.exists());
    }

    #[test]
    fn dispatch_preserves_stdin_arguments_and_exit_code() {
        let _integration_test = crate::parallel_test();
        let _integration_test = crate::parallel_test();
        let dir = tempfile::tempdir().unwrap();
        script(
            dir.path(),
            "foo",
            "printf '<%s>\\n' \"$@\"; IFS= read -r line; printf 'stdin:%s\\n' \"$line\"; exit 7",
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_dutchman"))
            .args(["foo", "a", "b c"])
            .env("PATH", dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .test_spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"hello world\n")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(7));
        assert_eq!(out.stdout, b"<a>\n<b c>\nstdin:hello world\n");
    }

    #[test]
    fn printer_commands_dispatch_to_the_print_companion() {
        let _integration_test = crate::parallel_test();
        let _integration_test = crate::parallel_test();
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("dutchman");
        executable(&binary, |file| {
            let mut source = std::fs::File::open(env!("CARGO_BIN_EXE_dutchman")).unwrap();
            std::io::copy(&mut source, file).unwrap();
        });
        script(dir.path(), "print", "printf '<%s>\\n' \"$@\"; exit 7");
        for (args, expected) in [
            (
                vec!["printers", "--json", "--config", "a b.toml"],
                "<printers>\n<--json>\n<--config>\n<a b.toml>\n",
            ),
            (
                vec!["--verbose", "printers", "--json"],
                "<printers>\n<--json>\n",
            ),
            (
                vec!["print", "a b.3mf", "--printer", "demo", "--yes"],
                "<print>\n<a b.3mf>\n<--printer>\n<demo>\n<--yes>\n",
            ),
        ] {
            let out = Command::new(&binary)
                .args(args)
                .env("PATH", dir.path())
                .test_output()
                .unwrap();
            assert_eq!(out.status.code(), Some(7));
            assert_eq!(out.stdout, expected.as_bytes());
        }
    }

    #[test]
    fn installed_pilot_accepts_its_own_flags_before_clap() {
        let _integration_test = crate::parallel_test();
        let _integration_test = crate::parallel_test();
        let dir = tempfile::tempdir().unwrap();
        script(
            dir.path(),
            "pilot",
            "printf 'installed Pilot'; printf ' <%s>' \"$@\"; printf '\\n'",
        );
        for args in [
            vec!["pilot", "--version"],
            vec!["--verbose", "pilot", "--own-flag", "b c"],
        ] {
            let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
                .args(&args)
                .env("PATH", dir.path())
                .test_output()
                .unwrap();
            assert!(out.status.success());
            let expected = if args.len() == 2 {
                "installed Pilot <--version>\n"
            } else {
                "installed Pilot <--own-flag> <b c>\n"
            };
            assert_eq!(out.stdout, expected.as_bytes());
        }
    }

    #[test]
    fn adjacent_tool_is_preferred_and_help_lists_it() {
        let _integration_test = crate::parallel_test();
        let _integration_test = crate::parallel_test();
        let adjacent = tempfile::tempdir().unwrap();
        let path = tempfile::tempdir().unwrap();
        let binary = adjacent.path().join("dutchman");
        executable(&binary, |file| {
            let mut source = std::fs::File::open(env!("CARGO_BIN_EXE_dutchman")).unwrap();
            std::io::copy(&mut source, file).unwrap();
        });
        script(adjacent.path(), "foo", "echo adjacent-1.0");
        script(path.path(), "foo", "echo path-2.0");
        let out = Command::new(&binary)
            .arg("foo")
            .env("PATH", path.path())
            .test_output()
            .unwrap();
        assert_eq!(out.stdout, b"adjacent-1.0\n");
        for args in [vec![], vec!["--help"]] {
            let out = Command::new(&binary)
                .args(args)
                .env("PATH", path.path())
                .test_output()
                .unwrap();
            assert!(out.status.success());
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(
                text.contains("Installed Dutchman CAD tools:\n  foo  adjacent-1.0"),
                "{text}"
            );
            assert!(!text.contains("path-2.0"), "{text}");
        }
    }

    #[test]
    fn non_utf8_arguments_pass_through() {
        let _integration_test = crate::parallel_test();
        let _integration_test = crate::parallel_test();
        use std::os::unix::ffi::OsStringExt;
        let dir = tempfile::tempdir().unwrap();
        script(dir.path(), "foo", "printf '%s' \"$1\"");
        let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
            .arg("foo")
            .arg(std::ffi::OsString::from_vec(vec![0xff, b'a']))
            .env("PATH", dir.path())
            .test_output()
            .unwrap();
        assert_eq!(out.stdout, [0xff, b'a']);
    }

    #[test]
    fn resolution_prefers_builtins_then_installed_tools_then_files() {
        let _integration_test = crate::parallel_test();
        let _integration_test = crate::parallel_test();
        let dir = tempfile::tempdir().unwrap();
        script(dir.path(), "formats", "echo external-formats");
        script(dir.path(), "foo", "echo external-foo");
        std::fs::write(dir.path().join("foo"), b"sentinel").unwrap();
        let run = |args: &[&str]| {
            Command::new(env!("CARGO_BIN_EXE_dutchman"))
                .current_dir(dir.path())
                .env("PATH", dir.path())
                .args(args)
                .test_output()
                .unwrap()
        };
        let out = run(&["formats"]);
        assert!(out.status.success());
        assert!(!String::from_utf8_lossy(&out.stdout).contains("external-formats"));
        assert_eq!(run(&["foo"]).stdout, b"external-foo\n");
        std::fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../dutchman-core/tests/fixtures/generated_unit_cube.f3d"
            ),
            dir.path().join("pilot"),
        )
        .unwrap();
        let out = run(&["convert", "pilot", "pilot.solidcraft", "--no-verify"]);
        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&out.stderr).contains("does not convert this kind of file"));
    }

    #[test]
    fn installed_tool_with_builtin_typo_name_runs() {
        let _integration_test = crate::parallel_test();
        let _integration_test = crate::parallel_test();
        let dir = tempfile::tempdir().unwrap();
        script(dir.path(), "conver", "echo installed");
        let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
            .arg("conver")
            .env("PATH", dir.path())
            .test_output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, b"installed\n");
    }
}

#[cfg(feature = "pilot")]
#[test]
fn pilot_version_falls_back_to_builtin() {
    let _integration_test = crate::parallel_test();
    let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .args(["pilot", "--version"])
        .env("PATH", "")
        .test_output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("0.1.0-beta.1"));
}

#[test]
fn bare_and_explicit_conversion_derive_and_protect_default_outputs() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../dutchman-core/tests/fixtures/generated_unit_cube.f3d"
        ),
        dir.path().join("part.f3d"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dutchman"))
            .current_dir(dir.path())
            .args(args)
            .env("PATH", "")
            .test_output()
            .unwrap()
    };
    for prefix in [vec![], vec!["convert"], vec!["--verbose"]] {
        let mut args = prefix;
        args.extend(["part.f3d", "--no-verify"]);
        let out = run(&args);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let output = dir.path().join("part.sc");
        assert!(std::fs::read(&output).unwrap().starts_with(b"PK"));
        std::fs::remove_file(output).unwrap();
    }
    let output = dir.path().join("part.sc");
    std::fs::write(&output, b"sentinel").unwrap();
    let modified = output.metadata().unwrap().modified().unwrap();
    let out = run(&["part.f3d", "--no-verify"]);
    assert!(out.status.success());
    assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
    assert_eq!(output.metadata().unwrap().modified().unwrap(), modified);
    assert!(dir.path().join("part (2).sc").is_file());
    assert!(run(&["part.f3d", "--force", "--no-verify"])
        .status
        .success());
    assert_ne!(std::fs::read(&output).unwrap(), b"sentinel");
    std::fs::write(&output, b"sentinel").unwrap();
    assert!(run(&["part.f3d", "part.sc", "--no-verify"])
        .status
        .success());
    assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
    // `part (2).sc` is a design Dutchman made from this file, so it is replaced in place
    // rather than numbered past.
    assert!(!dir.path().join("part (3).sc").exists());
    assert!(dir.path().join("part (2).sc").is_file());
    assert!(run(&["part.f3d", "part.sc", "--no-verify", "--replace"])
        .status
        .success());
    assert_ne!(std::fs::read(&output).unwrap(), b"sentinel");
    assert_eq!(
        run(&["part.f3d", "--force", "--no-clobber"]).status.code(),
        Some(2)
    );
    assert!(run(&["part.f3d", "-o", "other.sc", "--no-verify"])
        .status
        .success());
}

#[test]
fn default_output_extensions_and_input_protection() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dutchman"))
            .current_dir(dir.path())
            .args(args)
            .test_output()
            .unwrap()
    };
    std::fs::write(dir.path().join("part.FCStd"), b"sentinel").unwrap();
    for force in [vec![], vec!["--force"]] {
        let mut args = vec!["convert", "part.FCStd", "--to", "fcstd"];
        args.extend(force);
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&out.stderr).contains("is the input file"));
        assert_eq!(
            std::fs::read(dir.path().join("part.FCStd")).unwrap(),
            b"sentinel"
        );
    }
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../dutchman-core/tests/fixtures/generated_unit_cube.f3d"
        ),
        dir.path().join("part.F3D"),
    )
    .unwrap();
    assert!(run(&["part.F3D", "--to", "freecad"]).status.success());
    assert!(dir.path().join("part.FCMacro").is_file());
    for ext in ["step", "StP", "IPT", "f3z", "sldprt"] {
        let out = run(&[&format!("missing.{ext}")]);
        assert_eq!(out.status.code(), Some(1));
        assert!(!String::from_utf8_lossy(&out.stderr).contains("is not installed"));
    }
}

#[test]
fn builtin_command_wins_over_a_same_named_file() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("formats"), b"sentinel").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .current_dir(dir.path())
        .arg("formats")
        .test_output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("Fusion"));
}

#[test]
fn format_status_and_volunteer_invitation_follow_run_options() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.prt");
    let second = dir.path().join("second.prt");
    for path in [&first, &second] {
        std::fs::write(path, b"unclassified").unwrap();
    }
    let output = dir.path().join("out.sc");
    for option in [None, Some("--quiet"), Some("--json")] {
        let mut args = vec!["convert", first.to_str().unwrap(), output.to_str().unwrap()];
        args.extend(option);
        let out = dutchman(&args);
        assert_eq!(out.status.code(), Some(1));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if option == Some("--json") {
            let report = json_of(&out);
            assert_eq!(report["input"]["format"], "unclassified_part");
            assert_eq!(report["input"]["words"], "recognized, not read yet");
            assert!(!stderr.contains("Want to help"));
        } else {
            assert!(stdout.starts_with("Creo or NX .prt: recognized, not read yet\n"));
        }
        assert_eq!(
            stdout.matches("Want to help").count(),
            usize::from(option.is_none())
        );
        if option.is_none() {
            assert!(stdout.contains("https://dutchmancad.xyz/fixtures/"));
        }
        assert!(!stdout.contains("unknown format"));
        assert!(!output.exists());
        let mut args = vec![
            "convert-all",
            first.to_str().unwrap(),
            second.to_str().unwrap(),
            "--out-dir",
            dir.path().to_str().unwrap(),
        ];
        args.extend(option);
        let out = dutchman(&args);
        assert_eq!(out.status.code(), Some(1));
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            stdout.matches("Want to help").count(),
            usize::from(option.is_none())
        );
        if option.is_none() {
            let pitch = stdout
                .lines()
                .find(|l| l.starts_with("Want to help"))
                .unwrap();
            assert!(pitch.starts_with("Want to help Dutchman read Creo or NX better?"));
            assert!(pitch.contains("https://dutchmancad.xyz/fixtures/"));
            assert!(!pitch.contains("first") && !pitch.contains("second"));
        }
    }
}

#[test]
fn every_listed_format_has_reader_status() {
    let _integration_test = crate::parallel_test();
    let report = json_of(&dutchman(&["formats", "--json"]));
    let formats = report["formats"].as_array().unwrap();
    assert_eq!(formats.len(), dutchman_core::Format::ALL.len());
    for format in dutchman_core::Format::ALL {
        let row = formats.iter().find(|row| row["id"] == format.id()).unwrap();
        assert_eq!(row["words"], format.words());
        assert_eq!(
            row.get("level"),
            Some(&serde_json::json!(format.headline_level()))
        );
    }
}

#[test]
fn an_inconclusive_part_is_recognized_and_refused() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("inconclusive.prt");
    std::fs::write(&input, b"no recognized signature").unwrap();
    let output = dir.path().join("out.solidcraft");
    let out = dutchman(&[
        "convert",
        "--json",
        input.to_str().unwrap(),
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    let report = json_of(&out);
    assert_eq!(report["input"]["format"], "unclassified_part");
    assert_eq!(report["input"]["words"], "recognized, not read yet");
    assert!(report["error"]["message"]
        .as_str()
        .unwrap()
        .contains("not supported yet"));
    assert!(!output.exists());
}

#[test]
fn numbered_saves_select_the_newest_and_report_the_older_revision() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let inputs = dir.path().join("inputs");
    let outputs = dir.path().join("outputs");
    std::fs::create_dir_all(&inputs).unwrap();
    for name in ["bracket.prt.3", "bracket.prt.7"] {
        std::fs::write(inputs.join(name), b"unclassified").unwrap();
    }
    for json in [false, true] {
        let mut args = vec![
            "convert-all",
            inputs.to_str().unwrap(),
            "--out-dir",
            outputs.to_str().unwrap(),
        ];
        if json {
            args.push("--json");
        }
        let out = dutchman(&args);
        // An unclassified part is recognized but does not supply geometry; only the newest is attempted.
        assert_eq!(out.status.code(), Some(1));
        if json {
            let report = json_of(&out);
            assert_eq!(report["results"].as_array().unwrap().len(), 1);
            assert_eq!(
                report["results"][0]["input"]["path"],
                inputs.join("bracket.prt.7").to_str().unwrap()
            );
            assert_eq!(report["results"][0]["input"]["extension"], "prt.7");
            assert_eq!(report["skipped"], 1);
            assert_eq!(
                report["skipped_revisions"][0]["path"],
                inputs.join("bracket.prt.3").to_str().unwrap()
            );
        } else {
            let text = String::from_utf8(out.stdout).unwrap();
            assert!(text.contains("Creo or NX .prt.7: recognized, not read yet"));
            assert!(text.contains("bracket.prt.3: older revision; using "));
            assert!(text.contains("1 skipped (older revisions)"));
            assert!(!text.contains("Creo or NX .prt.3:"));
        }
    }
}

#[test]
fn numbered_default_outputs_use_the_base_name_and_keep_existing_files() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bracket.prt.7");
    let output = dir.path().join("bracket.sc");
    std::fs::write(&input, b"#UGC:2").unwrap();
    std::fs::write(&output, b"keep this design").unwrap();
    let out = dutchman(&[input.to_str().unwrap()]);
    assert!(!out.status.success());
    assert_eq!(std::fs::read(output).unwrap(), b"keep this design");
    assert!(!dir.path().join("bracket.prt.sc").exists());
}

/// Off a terminal the text mode prints no progress lines: the error is the only stderr line.
fn assert_text_error_with_progress(out: &Output, _input: &std::path::Path, expected: &str) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<_> = stderr.lines().collect();
    assert_eq!(lines, [expected]);
}

fn assert_progress_json(out: &Output) -> Vec<serde_json::Value> {
    let text = std::str::from_utf8(&out.stderr).unwrap();
    let events: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(!events.is_empty());
    for event in &events {
        assert_eq!(event["schema"], "dutchman.progress/1");
        assert!(event["elapsed_ms"].is_u64());
        assert!(event["designs_read"].is_u64());
        assert!(event["heartbeat"].is_boolean());
    }
    assert!(events
        .windows(2)
        .all(|pair| pair[0]["elapsed_ms"].as_u64() <= pair[1]["elapsed_ms"].as_u64()));
    events
}

#[test]
fn conversion_progress_stays_on_stderr_and_quiet_suppresses_it() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("progress.sc");
    for batch in [false, true] {
        for json in [false, true] {
            for flag in [None, Some("--quiet"), Some("-q")] {
                let quiet = flag.is_some();
                let mut args = vec![if batch { "convert-all" } else { "convert" }, "--no-verify"];
                if json {
                    args.push("--json");
                }
                if let Some(flag) = flag {
                    args.push(flag);
                }
                let input = fixture("generated_unit_cube.f3d");
                args.push(&input);
                if batch {
                    args.push("--out-dir");
                }
                args.push(if batch {
                    dir.path().to_str().unwrap()
                } else {
                    output.to_str().unwrap()
                });
                let out = dutchman(&args);
                assert_eq!(
                    out.status.code(),
                    Some(0),
                    "{}",
                    String::from_utf8_lossy(&out.stderr)
                );
                let stdout = String::from_utf8_lossy(&out.stdout);
                assert!(!stdout.contains("s elapsed"));
                assert!(!stdout.contains("dutchman.progress/1"));
                if quiet {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    assert!(!stderr.contains("s elapsed"));
                    assert!(!stderr.contains("dutchman.progress/1"));
                    if json {
                        assert!(out.stderr.is_empty());
                    }
                } else if json {
                    let events = assert_progress_json(&out);
                    assert!(events.iter().any(|event| event["stage"] == "decode"));
                    assert!(events.iter().any(|event| event["stage"] == "project"));
                    let last = events.last().unwrap();
                    assert_eq!(last["stage"], "write");
                    assert_eq!(last["designs_read"], 1);
                    assert_eq!(last["designs_total"], 1);
                } else {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    // Piped stderr is not a terminal: no progress lines.
                    assert!(!stderr.contains("designs read"));
                    assert!(!stderr.contains("s elapsed"));
                    assert!(!stderr.contains('\r'));
                    assert!(!stderr.contains('\x1b'));
                }
                if json {
                    let report = json_of(&out);
                    assert_eq!(report["ok"], true);
                    assert_eq!(
                        report["schema"],
                        if batch {
                            "dutchman.convert-all/1"
                        } else {
                            "dutchman.convert/1"
                        }
                    );
                    assert!(report.get("heartbeat").is_none());
                }
            }
        }
    }
}

#[test]
fn inspection_progress_leaves_the_final_json_report_on_stdout() {
    let _integration_test = crate::parallel_test();
    for quiet in [false, true] {
        let input = fixture("generated_unit_cube.f3d");
        let mut args = vec!["inspect", "--json", &input];
        if quiet {
            args.push("--quiet");
        }
        let out = dutchman(&args);
        assert_eq!(out.status.code(), Some(0));
        let report = json_of(&out);
        assert_eq!(report["schema"], "dutchman.inspect/1");
        assert_eq!(report["ok"], true);
        assert!(report.get("heartbeat").is_none());
        if quiet {
            assert!(out.stderr.is_empty());
        } else {
            let events = assert_progress_json(&out);
            assert_eq!(events.last().unwrap()["designs_read"], 1);
            assert_eq!(events.last().unwrap()["stage"], "map");
        }
    }
}

#[cfg(feature = "freecad")]
#[test]
fn techdraw_dxf_exports_page_text_and_reports_missing_ir_geometry() {
    let _integration_test = crate::parallel_test();
    let formats = json_of(&dutchman(&["formats", "--json"]));
    assert_eq!(formats["drawings"][0]["input"], "freecad_document");
    assert_eq!(formats["drawings"][0]["output"], "dxf");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/techdraw.FCStd");
    let folder = tempfile::tempdir().unwrap();
    let input = folder.path().join("box.FCStd");
    std::fs::copy(fixture, &input).unwrap();
    std::fs::create_dir(folder.path().join("box.dxf")).unwrap();
    let result = dutchman(&["convert", input.to_str().unwrap(), "--to", "dxf", "--json"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["pages"][0]["name"], "Page");
    assert_eq!(
        report["pages"][0]["dimension_representation"],
        "lines_and_text"
    );
    assert_eq!(report["pages"][0]["entities_per_layer"]["DIMENSIONS"], 8);
    assert_eq!(report["pages"][0]["entities_per_layer"]["FRAME"], 6);
    assert_eq!(report["pages"][0]["entities_per_layer"]["TITLE_BLOCK"], 1);
    assert_eq!(report["pages"][0]["entities_per_layer"]["ANNOTATIONS"], 2);
    assert_eq!(report["pages"][0]["entities_per_layer"]["VIEW_0_Front"], 0);
    let losses = report["pages"][0]["losses"].as_array().unwrap();
    for subject in ["Front", "Top"] {
        assert!(
            losses.iter().any(|l| l["subject"] == subject
                && l["level"] == "Dropped"
                && l["upstream"] == "cadmpeg"),
            "{losses:?}"
        );
    }
    assert!(
        losses.iter().any(|loss| loss["subject"] == "Length"
            && loss["level"] == "Degraded"
            && loss["message"]
                .as_str()
                .is_some_and(|message| message.contains("generated non-associative lines"))),
        "{losses:?}"
    );
    let output = folder.path().join("box-Page.dxf");
    let text = std::fs::read_to_string(&output).unwrap();
    let lines: Vec<_> = text.lines().collect();
    let (records, remainder) = lines.as_chunks::<2>();
    assert!(remainder.is_empty());
    let pairs: Vec<_> = records
        .iter()
        .map(|[code, value]| (*code, *value))
        .collect();
    assert_eq!(pairs.iter().filter(|p| **p == ("0", "TEXT")).count(), 4);
    assert_eq!(
        pairs.iter().filter(|p| **p == ("8", "ANNOTATIONS")).count(),
        2
    );
    let annotation_entities: Vec<_> = text
        .split("0\nTEXT\n")
        .filter(|entity| entity.contains("8\nANNOTATIONS\n"))
        .collect();
    assert_eq!(annotation_entities.len(), 2);
    assert!(annotation_entities[0].contains("20\n100\n40\n5\n"));
    assert!(annotation_entities[1].contains("20\n93\n40\n5\n"));
    assert!(pairs.contains(&("10", "120")));
    assert!(text.contains("Synthetic box"));
    assert!(!text.contains("%.2w"));
    let retry = dutchman(&["convert", input.to_str().unwrap(), "--to", "dxf", "--json"]);
    assert!(retry.status.success());
    assert_eq!(std::fs::read_to_string(&output).unwrap(), text);
    assert!(folder.path().join("box-Page (2).dxf").is_file());
    let forced = dutchman(&[
        "convert",
        input.to_str().unwrap(),
        "--to",
        "dxf",
        "--replace",
        "--page",
        "Page",
        "--json",
    ]);
    assert!(forced.status.success());
    assert_eq!(std::fs::read_to_string(&output).unwrap(), text);
    let mut model =
        dutchman_core::read_drawings(&input, &mut dutchman_core::Report::default()).unwrap();
    let note = model
        .ir
        .model
        .pmi
        .iter()
        .position(|annotation| {
            annotation
                .native_ref
                .as_ref()
                .is_some_and(|object| object.as_str().ends_with("#Note"))
        })
        .unwrap();
    model.ir.model.pmi[note].visible = Some(false);
    let pages = dutchman_dxf::pages(&model, None, &mut dutchman_core::Report::default()).unwrap();
    assert_eq!(pages[0].entities_per_layer["ANNOTATIONS"], 0);
    assert!(pages[0]
        .report
        .losses()
        .iter()
        .any(|loss| loss.subject == "Note" && loss.detail.contains("hidden")));
    model.ir.model.pmi[note].visible = Some(true);
    let cadmpeg_ir::pmi::PmiDefinition::Presentation(presentation) =
        &mut model.ir.model.pmi[note].definition
    else {
        panic!("a note is a presentation")
    };
    presentation.text = Some("first\n\nthird".into());
    let pages = dutchman_dxf::pages(&model, None, &mut dutchman_core::Report::default()).unwrap();
    assert_eq!(pages[0].entities_per_layer["ANNOTATIONS"], 2);
    let text = String::from_utf8(pages[0].bytes.clone()).unwrap();
    assert!(text.contains("20\n86\n"));
    assert!(!text.contains("20\n93\n"));
}

#[cfg(feature = "freecad")]
#[test]
fn drawing_only_pages_support_selection_and_output_rules() {
    let _integration_test = crate::parallel_test();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/techdraw-pages.FCStd");
    let folder = tempfile::tempdir().unwrap();
    let result = dutchman(&[
        "convert",
        fixture.to_str().unwrap(),
        "--to",
        "dxf",
        "-o",
        folder.path().to_str().unwrap(),
        "--json",
    ]);
    assert!(
        result.status.success(),
        "{} {}",
        String::from_utf8_lossy(&result.stderr),
        String::from_utf8_lossy(&result.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["pages"].as_array().unwrap().len(), 2);
    assert!(report["pages"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["dimension_representation"] == "none"));
    for name in ["First", "Second"] {
        assert!(folder
            .path()
            .join(format!("techdraw-pages-{name}.dxf"))
            .exists());
    }
    let selected = folder.path().join("selected.dxf");
    let result = dutchman(&[
        "convert",
        fixture.to_str().unwrap(),
        "--to",
        "dxf",
        "--page",
        "Second",
        "-o",
        selected.to_str().unwrap(),
        "--json",
    ]);
    assert!(result.status.success());
    let text = std::fs::read_to_string(&selected).unwrap();
    assert!(text.contains("Second"));
    assert!(!text.contains("First"));
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["pages"].as_array().unwrap().len(), 1);
    let missing = dutchman(&[
        "convert",
        fixture.to_str().unwrap(),
        "--to",
        "dxf",
        "--page",
        "Absent",
        "-o",
        selected.to_str().unwrap(),
        "--json",
    ]);
    assert!(!missing.status.success());
    assert_eq!(std::fs::read_to_string(&selected).unwrap(), text);
    let part = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/design_history.FCStd");
    let no_page = dutchman(&[
        "convert",
        part.to_str().unwrap(),
        "--to",
        "dxf",
        "-o",
        selected.to_str().unwrap(),
        "--json",
    ]);
    assert!(!no_page.status.success());
    let report: serde_json::Value = serde_json::from_slice(&no_page.stdout).unwrap();
    assert!(report["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no TechDraw page"));
}

#[cfg(feature = "freecad")]
#[test]
fn neutral_techdraw_fixtures_keep_templates_dimensions_and_units() {
    let _integration_test = crate::parallel_test();
    for (fixture, value, dimension_entities, frame_entities, representation) in [
        ("techdraw", Some("30"), 8, 6, "lines_and_text"),
        ("techdraw-pages", None, 0, 6, "none"),
        (
            "cadmpeg-techdraw-views",
            Some("30"),
            24,
            8,
            "lines_and_text",
        ),
        (
            "cadmpeg-techdraw-dimensions",
            Some("R7"),
            35,
            8,
            "partial_lines_and_text",
        ),
        (
            "cadmpeg-techdraw-variants",
            Some("R11"),
            43,
            8,
            "partial_lines_and_text",
        ),
    ] {
        let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../dutchman-core/tests/fixtures/{fixture}.FCStd"));
        let model =
            dutchman_core::read_drawings(&input, &mut dutchman_core::Report::default()).unwrap();
        let pages =
            dutchman_dxf::pages(&model, None, &mut dutchman_core::Report::default()).unwrap();
        assert_eq!(
            pages.len(),
            if value.is_none() { 2 } else { 1 },
            "{fixture}"
        );
        for page in &pages {
            let text = std::str::from_utf8(&page.bytes).unwrap();
            assert!(text.contains("$INSUNITS\n70\n4\n"), "{fixture}");
            assert!(text.contains("$LIMMAX\n10\n210\n20\n297\n"), "{fixture}");
            assert_eq!(
                page.entities_per_layer["FRAME"], frame_entities,
                "{fixture}"
            );
            assert_eq!(
                page.entities_per_layer["DIMENSIONS"], dimension_entities,
                "{fixture}"
            );
            assert_eq!(page.entities_per_layer["TITLE_BLOCK"], 1, "{fixture}");
            assert!(page.entities_per_layer["ANNOTATIONS"] > 0, "{fixture}");
            assert!(text.contains("100\nAcDbText\n"), "{fixture}");
            assert!(text.contains("40\n4\n"), "template text height: {fixture}");
            let dimension_texts: Vec<_> = text
                .split("0\nTEXT\n")
                .skip(1)
                .filter(|entity| entity.contains("8\nDIMENSIONS\n"))
                .collect();
            assert_eq!(page.dimension_representation, representation, "{fixture}");
            if let Some(value) = value {
                // The dimension's own text is written, with generated lines.
                assert!(
                    dimension_texts
                        .iter()
                        .any(|entity| entity.contains(&format!("1\n{value}\n"))),
                    "{fixture}: {text}"
                );
                assert!(
                    text.contains("100\nAcDbEntity\n8\nDIMENSIONS\n"),
                    "dimension entities: {fixture}"
                );
                assert!(
                    page.report
                        .losses()
                        .iter()
                        .any(|loss| loss.subject == "Front"
                            && loss.detail.contains("view curves are unavailable")),
                    "{fixture}"
                );
            }
            if fixture.contains("views")
                || fixture.contains("dimensions")
                || fixture.contains("variants")
            {
                assert!(text.contains("1\nEdited title\n"));
                assert!(text.contains("0\nCIRCLE\n"));
                assert!(text.contains("0\nARC\n"));
            }
            if fixture.contains("dimensions") || fixture.contains("variants") {
                // The angle dimension is written as text with no lines.
                assert!(page
                    .report
                    .losses()
                    .iter()
                    .any(|loss| loss.subject == "Angle" && loss.detail.contains("text only")));
            }
        }
    }
}

#[cfg(feature = "freecad")]
#[test]
fn neutral_view_curves_keep_placement_visibility_and_source_layers() {
    let _integration_test = crate::parallel_test();
    let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../dutchman-core/tests/fixtures/techdraw.FCStd");
    let mut model =
        dutchman_core::read_drawings(&input, &mut dutchman_core::Report::default()).unwrap();
    let view = model
        .ir
        .model
        .drawings
        .iter_mut()
        .find(|d| {
            d.native_ref
                .as_ref()
                .is_some_and(|object| object.as_str().ends_with("#Front"))
        })
        .unwrap();
    let cadmpeg_ir::drawings::DrawingDefinition::View(stated) = &mut view.definition else {
        panic!("Front is a view")
    };
    for (source, visibility, displayed) in [
        (Some("cosmetic"), "hidden", true),
        (Some("center_line"), "visible", true),
        (None, "visible", false),
    ] {
        let mut wire = serde_json::json!({
            "geometry": {"kind": "line", "start": [1,2], "end": [3,4]},
            "visibility": visibility, "displayed": displayed
        });
        if let Some(source) = source {
            wire["source"] = source.into();
        }
        stated.curves.push(serde_json::from_value(wire).unwrap());
    }
    let pages = dutchman_dxf::pages(&model, None, &mut dutchman_core::Report::default()).unwrap();
    let page = &pages[0];
    assert_eq!(page.entities_per_layer["VIEW_0_Front_COSMETIC_HIDDEN"], 1);
    assert_eq!(page.entities_per_layer["VIEW_0_Front_CENTER"], 1);
    assert_eq!(page.entities_per_layer["VIEW_0_Front"], 0);
    let text = std::str::from_utf8(&page.bytes).unwrap();
    assert!(text.contains("2\nVIEW_0_Front_COSMETIC_HIDDEN\n70\n0\n62\n7\n6\nHIDDEN\n"));
    assert!(text.contains("2\nVIEW_0_Front_CENTER\n70\n0\n62\n7\n6\nCENTER\n"));
}

#[test]
fn an_estimate_above_free_memory_does_not_refuse() {
    let _integration_test = crate::parallel_test();
    let Some(available) = dutchman::choices::available_memory() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("synthetic.step");
    let output = dir.path().join("never-written.sc");
    // Sparse metadata is enough for the estimator; no design bytes are read or allocated.
    std::fs::File::create(&input)
        .unwrap()
        .set_len(available.saturating_add(2_000_000_000))
        .unwrap();
    let out = dutchman(&[
        "convert",
        input.to_str().unwrap(),
        output.to_str().unwrap(),
        "--preset",
        "full",
        "--json",
    ]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "the decoder's file-size guard takes over: {out:?}"
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!report["error"]["message"]
        .as_str()
        .unwrap()
        .contains("needs about"));
}

#[cfg(all(debug_assertions, unix))]
#[test]
fn a_check_stopped_for_memory_keeps_the_design_unverified() {
    let _integration_test = crate::parallel_test();
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("solidcraft-cli");
    std::fs::write(
        &cli,
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'solidcraft-cli 0.53.2'; exit 0; fi\nsleep 2\n",
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let input = fixture("generated_unit_cube.f3d");
    let output = dir.path().join("kept.sc");
    let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .args(["convert", &input, output.to_str().unwrap(), "--json"])
        .args(["--solidcraft", cli.to_str().unwrap()])
        .env("DUTCHMAN_TEST_CHECK_LOW_MEMORY", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["ok"], true);
    assert_ne!(report["verification"]["status"], "verified", "{report}");
    assert!(
        report.to_string().contains("History check stopped"),
        "{report}"
    );
    assert!(output.exists());
    // Memory checks turned off leave the check alone: this one then runs out its own time.
    let forced = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .args(["convert", &input, output.to_str().unwrap(), "--json"])
        .args(["--solidcraft", cli.to_str().unwrap()])
        .args(["--no-memory-check", "--verify-timeout", "1", "--force"])
        .env("DUTCHMAN_TEST_CHECK_LOW_MEMORY", "1")
        .output()
        .unwrap();
    assert!(forced.status.success(), "{forced:?}");
    assert!(
        !String::from_utf8_lossy(&forced.stdout).contains("History check stopped"),
        "{forced:?}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn running_low_on_memory_stops_a_conversion_with_exit_two_or_a_failed_result() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("synthetic.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    let low = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dutchman"))
            .args(args)
            .env("DUTCHMAN_TEST_LOW_MEMORY", "1")
            .output()
            .unwrap()
    };
    let output = dir.path().join("out.sc");
    let single = low(&[
        "convert",
        input.to_str().unwrap(),
        output.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(single.status.code(), Some(2), "{single:?}");
    let report: serde_json::Value = serde_json::from_slice(&single.stdout).unwrap();
    assert!(report["error"]["message"]
        .as_str()
        .unwrap()
        .starts_with("stopped before this computer ran out of memory"));
    let batch = low(&[
        "convert-all",
        input.to_str().unwrap(),
        "--out-dir",
        dir.path().join("batch").to_str().unwrap(),
        "--json",
    ]);
    let report: serde_json::Value = serde_json::from_slice(&batch.stdout).unwrap();
    assert_eq!(report["failed"], 1, "{report}");
    assert!(report["results"][0]["error"]["message"]
        .as_str()
        .unwrap()
        .starts_with("stopped before this computer ran out of memory"));
    let off = low(&[
        "convert",
        input.to_str().unwrap(),
        output.to_str().unwrap(),
        "--no-memory-check",
        "--no-verify",
        "--json",
    ]);
    assert_eq!(off.status.code(), Some(0), "{off:?}");
}

#[test]
fn part_positions_reports_keep_estimates_text_only_and_respect_quiet() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = PathBuf::from(fixture("synthetic_cube.ipt"));
    let output = dir.path().join("cube.solidcraft");
    for (flags, mode) in [
        (vec![], "smart"),
        (vec!["--quiet"], "smart"),
        (vec!["--json"], "smart"),
        (vec!["--json", "--stored-placements"], "first-placed"),
        (
            vec!["--json", "--part-positions", "last-shown"],
            "last-shown",
        ),
    ] {
        let mut args = vec![
            "convert",
            input.to_str().unwrap(),
            output.to_str().unwrap(),
            "--no-verify",
            "--preset",
            "fast",
        ];
        args.extend(flags.iter().copied());
        let out = dutchman(&args);
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            text.contains("Estimate: under 0.1 GB, under a minute"),
            flags.is_empty(),
            "{text}"
        );
        if flags.contains(&"--json") {
            let report: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert!(report["estimate"]["peak_bytes"].is_u64());
            assert!(report["estimate"]["seconds"].is_u64());
            assert_eq!(report["part_positions"]["mode"], mode);
            assert_eq!(report["part_positions"]["total"], 0);
            assert_eq!(
                report["choices"],
                serde_json::json!({"preset": "fast", "history": false, "sketches": false, "joints": false, "part_positions":mode, "stored_placements":mode=="first-placed"})
            );
        }
    }
}

#[test]
fn part_positions_and_narrowing_choices_invalidate_journal_reuse() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = fixture("synthetic_cube.ipt");
    let out_dir = dir.path().join("out");
    let journal = dir.path().join("journal.jsonl");
    let run = |sketches: bool, positions: &str| {
        let mut args = vec![
            "convert-all",
            &input,
            "--out-dir",
            out_dir.to_str().unwrap(),
            "--journal",
            journal.to_str().unwrap(),
            "--preset",
            "full",
            "--part-positions",
            positions,
            "--no-history",
            "--no-joints",
            "--no-memory-check",
            "--no-verify",
            "--json",
        ];
        if !sketches {
            args.push("--no-sketches");
        }
        json_of(&dutchman(&args))
    };
    let first = run(true, "smart");
    assert_eq!(first["converted"], 1, "{first}");
    assert_eq!(first["resumed"], 0);
    assert_eq!(
        first["results"][0]["choices"],
        serde_json::json!({"preset": "full", "history": false, "sketches": true, "joints": false, "part_positions":"smart", "stored_placements":false})
    );
    assert_eq!(run(true, "smart")["resumed"], 1);
    let changed = run(false, "smart");
    assert_eq!(
        changed["resumed"], 0,
        "changing a choice must reconvert: {changed}"
    );
    assert_eq!(changed["results"][0]["choices"]["sketches"], false);
    let moved = run(false, "first-placed");
    assert_eq!(
        moved["resumed"], 0,
        "changing part positions must reconvert"
    );
    assert_eq!(
        moved["results"][0]["choices"]["part_positions"],
        "first-placed"
    );
    assert_eq!(moved["results"][0]["choices"]["stored_placements"], true);
    assert_eq!(run(false, "first-placed")["resumed"], 1);
}

#[test]
fn threads_accepts_serial_and_auto_on_conversion_commands() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = fixture("generated_unit_cube.f3d");
    let huge = usize::MAX.to_string();
    for threads in ["0", "1", "4", huge.as_str()] {
        let output = dir.path().join(format!("threads-{threads}.sc"));
        let out = dutchman(&[
            "convert",
            input.as_str(),
            output.to_str().unwrap(),
            "--threads",
            threads,
            "--no-verify",
            "--json",
        ]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            report["threads"]["requested"],
            threads.parse::<u64>().unwrap()
        );
        assert_eq!(report["threads"]["used"], 1);
        for args in [
            vec![
                "convert-all",
                input.as_str(),
                "--out-dir",
                dir.path().to_str().unwrap(),
                "--threads",
                threads,
                "--help",
            ],
            vec![
                "watch",
                dir.path().to_str().unwrap(),
                "--out-dir",
                dir.path().to_str().unwrap(),
                "--threads",
                threads,
                "--help",
            ],
        ] {
            assert!(dutchman(&args).status.success());
        }
    }
}

#[cfg(feature = "freecad")]
#[test]
fn part_threads_keep_assembly_json_and_design_bytes_identical() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = fixture("freecad-1.1.4-A01/A01a.FCStd");
    let output = dir.path().join("assembly.solidcraft");
    let mut previous = None;
    for threads in ["1", "4"] {
        let out = dutchman(&[
            "convert",
            &input,
            output.to_str().unwrap(),
            "--threads",
            threads,
            "--replace",
            "--no-verify",
            "--solidcraft-version",
            "0.26.0",
            "--preset",
            "full",
            "--no-memory-check",
            "--json",
            "--quiet",
        ]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let mut report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        report.as_object_mut().unwrap().remove("threads");
        let design = std::fs::read(&output).unwrap();
        if let Some((before_report, before_design)) = previous {
            assert_eq!(before_report, report);
            assert_eq!(before_design, design);
        }
        previous = Some((report, design));
    }
}

/// Conversion lines without the target line and optional installed-version notice.
/// The report with its closing "notes are summarized ... --verbose" line removed.
fn without_notes_hint(stdout: &str) -> String {
    stdout
        .lines()
        .filter(|line| !(line.starts_with("(notes are summarized in plain words")))
        .map(|line| format!("{line}\n"))
        .collect()
}

fn without_target_line(stdout: &str) -> Vec<&str> {
    let (target, rest): (Vec<&str>, Vec<&str>) = stdout
        .lines()
        .partition(|line| line.starts_with("Target SolidCraft "));
    assert_eq!(target.len(), 1, "{stdout}");
    rest.into_iter()
        .filter(|line| {
            !(line.starts_with("Found SolidCraft ")
                && line.contains("newer than the supported range "))
                && !line.starts_with("This file needs SolidCraft ")
        })
        .collect()
}

#[test]
fn target_line_filter_drops_the_whole_newer_version_notice() {
    let _integration_test = crate::parallel_test();
    let [major, minor] = dutchman_solidcraft::NEWEST_SOLIDCRAFT;
    let [floor_major, floor_minor, floor_patch] = dutchman_solidcraft::OLDEST_SOLIDCRAFT;
    let range = format!("{floor_major}.{floor_minor}.{floor_patch} through {major}.{minor}.x");
    let newer = format!("{major}.{}.0", minor + 1);
    let stdout = format!("Target SolidCraft 0.69\nFound SolidCraft {newer}, newer than the supported range {range}. Designs are written for 0.69 and open fine in {newer}. If a check fails, install a newer Dutchman. You can also choose a solidcraft-cli in that range.\nConverted design\n");
    assert_eq!(without_target_line(&stdout), vec!["Converted design"]);
}

#[test]
fn a_conversion_without_solidcraft_says_once_which_release_the_file_needs() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        fixture("generated_unit_cube.f3d"),
        dir.path().join("part.f3d"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_dutchman"))
            .current_dir(dir.path())
            .args(["convert", "part.f3d", "--replace", "--no-verify"])
            .args(args)
            .env("PATH", "")
            .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none")
            .env_remove("SOLIDCRAFT_CLI")
            .test_output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let needs = |stdout: &str| {
        stdout
            .matches("This file needs SolidCraft 0.69 or newer")
            .count()
    };
    let json: serde_json::Value = serde_json::from_str(&run(&["--json"])).unwrap();
    assert_eq!(json["solidcraft"]["target_reason"], "no_cli");
    assert_eq!(json["solidcraft"]["target"], "0.69");
    let none = run(&[]);
    assert_eq!(needs(&none), 1, "{none}");
    let picked = run(&["--solidcraft-version", "0.60.0"]);
    assert!(!picked.contains("This file needs"), "{picked}");
}

#[test]
fn solidcraft_output_extensions_follow_the_target_and_accept_explicit_names() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        fixture("generated_unit_cube.f3d"),
        dir.path().join("part.f3d"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_dutchman"))
            .current_dir(dir.path())
            .args(args)
            .env("PATH", "")
            .env_remove("SOLIDCRAFT_CLI")
            .test_output()
            .unwrap()
    };
    for (target, extension) in [("0.25.0", "solidcraft"), ("0.25.1", "sc"), ("0.27.0", "sc")] {
        let out = run(&[
            "convert",
            "part.f3d",
            "--solidcraft-version",
            target,
            "--no-verify",
            "--json",
        ]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let output = format!("part.{extension}");
        assert_eq!(json_of(&out)["output"]["path"], output);
        assert!(std::fs::read(dir.path().join(&output))
            .unwrap()
            .starts_with(b"PK"));
        std::fs::remove_file(dir.path().join(output)).unwrap();
    }
    let newest = run(&["part.f3d", "--no-verify", "--json"]);
    assert!(newest.status.success());
    assert_eq!(json_of(&newest)["output"]["path"], "part.sc");
    for extension in ["sc", "solidcraft", "solvecraft", "SC"] {
        for target in ["0.25.0", "0.25.1"] {
            let output = format!("explicit.{extension}");
            let out = run(&[
                "convert",
                "part.f3d",
                "-o",
                &output,
                "--replace",
                "--solidcraft-version",
                target,
                "--no-verify",
                "--json",
            ]);
            assert!(
                out.status.success(),
                "{} {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .last()
                    .unwrap_or("")
            );
            let report = json_of(&out);
            assert_eq!(report["output"]["path"], output);
            assert_eq!(report["output"]["format"], "solidcraft/23");
            assert!(std::fs::read(dir.path().join(output))
                .unwrap()
                .starts_with(b"PK"));
        }
    }
}

#[test]
fn repro_cli_writes_a_private_kit_and_reports_success_or_failure() {
    let _integration_test = crate::parallel_test();
    for (name, status) in [
        ("generated_unit_cube.f3d", "no_failure_to_reproduce"),
        ("container_metadata_only.f3d", "failure"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let output = dutchman(&[
            "repro",
            &fixture(name),
            "--out",
            dir.path().to_str().unwrap(),
            "--json",
        ]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(result["schema"], "dutchman.repro/1");
        assert_eq!(result["anonymous"]["status"], status);
        assert!(result.get("local_key").is_none());
        assert!(
            result["summary"]
                .as_str()
                .unwrap()
                .contains("Do not share")
                .then_some(())
                .is_some()
                || result["summary"].as_str().unwrap().contains("Never share")
        );
        let kit = dir.path().join("kit");
        assert!(kit.join("anonymous.json").is_file());
        assert!(kit.join("local-key.json").is_file());
        assert!(kit.join("next-steps.md").is_file());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        let again = dutchman(&[
            "repro",
            &fixture(name),
            "--out",
            dir.path().to_str().unwrap(),
        ]);
        assert_eq!(again.status.code(), Some(1));
    }
}

#[test]
fn shared_reports_never_include_home_directory_or_absolute_input_path() {
    let _integration_test = crate::parallel_test();
    for fixture_name in ["generated_unit_cube.f3d", "container_metadata_only.f3d"] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home/alice-example");
        let designs = home.join("Designs");
        std::fs::create_dir_all(&designs).unwrap();
        // Both fixtures are synthetic; exercise successful and failed conversions.
        let input = designs.join("part.f3d");
        std::fs::copy(fixture(fixture_name), &input).unwrap();
        for (command, shared) in [
            ("diagnose", "diagnose/report.txt"),
            ("investigate", "summary.md"),
            ("repro", "kit/anonymous.json"),
        ] {
            // Keep outputs under the same fake home to catch output-path leaks too.
            let out = home.join(command);
            let mut args = vec![
                command,
                input.to_str().unwrap(),
                "--out",
                out.to_str().unwrap(),
            ];
            if command == "investigate" {
                args.push("--no-compare");
            }
            // A design that cannot be read exits non-zero but still writes its shareable report.
            let output = dutchman(&args);
            let text = std::fs::read_to_string(out.join(shared)).unwrap_or_else(|error| {
                panic!(
                    "{command} on {fixture_name} wrote no {shared} ({error}): {}\n{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
            });
            assert!(!text.contains("alice-example"), "{shared}: {text}");
            assert!(!text.contains(input.to_str().unwrap()), "{shared}: {text}");
            assert!(!text.contains(home.to_str().unwrap()), "{shared}: {text}");
        }
    }
}

// ---- dutchman diagnose, convert --part and the memory stop ----

fn dutchman_with(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dutchman"));
    command.args(args);
    for (key, value) in env {
        command.env(key, value);
    }
    command.test_output().unwrap()
}

/// As [`dutchman_with`], with no SolidCraft CLI to find, so a check that a test expects to be
/// skipped is not run by a CLI the environment happens to name.
#[cfg(feature = "freecad")]
fn dutchman_without_solidcraft(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dutchman"));
    command
        .args(args)
        .env("PATH", "")
        .env_remove("SOLIDCRAFT_CLI");
    for (key, value) in env {
        command.env(key, value);
    }
    command.test_output().unwrap()
}

#[cfg(feature = "freecad")]
fn diagnose_report(out: &std::path::Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(out.join("diagnose/report.json")).unwrap()).unwrap()
}

/// A multi-part public fixture diagnosed once: its report and the private names of its parts.
#[cfg(feature = "freecad")]
fn diagnosed_assembly(dir: &std::path::Path) -> (serde_json::Value, Vec<(u64, String)>) {
    let out = dutchman(&[
        "diagnose",
        &fixture("product_assembly.FCStd"),
        "--out",
        dir.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let key: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("diagnose/local-key.json")).unwrap())
            .unwrap();
    let names = key["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["part"].as_u64().unwrap(),
                p["name"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    (diagnose_report(dir), names)
}

/// The number and name of a part of the fixture that has geometry of its own.
#[cfg(feature = "freecad")]
fn leaf_part(report: &serde_json::Value, names: &[(u64, String)]) -> (u64, String) {
    let part = report["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "part" && p["entities"].as_u64().unwrap() > 0)
        .unwrap();
    let number = part["part"].as_u64().unwrap();
    let name = names.iter().find(|(n, _)| *n == number).unwrap().1.clone();
    (number, name)
}

#[test]
#[cfg(feature = "freecad")]
fn diagnose_ranks_the_failing_part_first_and_part_reproduces_it_alone() {
    let _integration_test = crate::parallel_test();
    let clean = tempfile::tempdir().unwrap();
    let (report, names) = diagnosed_assembly(clean.path());
    assert_eq!(report["schema"], "dutchman.diagnose/1");
    assert_eq!(report["status"], "complete");
    assert!(report["parts"].as_array().unwrap().len() >= 3);
    assert_eq!(report["summary"]["failed"], 0);
    let (target, name) = leaf_part(&report, &names);

    // The writer is made to fail on that one part, here and in `convert --part`.
    let env = [("DUTCHMAN_TEST_FAIL_MODEL", name.as_str())];
    let dir = tempfile::tempdir().unwrap();
    let out = dutchman_with(
        &[
            "diagnose",
            &fixture("product_assembly.FCStd"),
            "--out",
            dir.path().to_str().unwrap(),
            "--json",
        ],
        &env,
    );
    let result = json_of(&out);
    assert_eq!(result["schema"], "dutchman.diagnose/1");
    let report = diagnose_report(dir.path());
    let parts = report["parts"].as_array().unwrap();
    // Parts that share a name fail together.
    let failing: Vec<u64> = names
        .iter()
        .filter(|(n, part_name)| {
            *part_name == name
                && report["parts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["part"] == *n && p["entities"].as_u64().unwrap() > 0)
        })
        .map(|(n, _)| *n)
        .collect();
    assert!(failing.contains(&target));
    assert!(
        failing.contains(&parts[0]["part"].as_u64().unwrap()),
        "{report}"
    );
    assert_eq!(parts[0]["rank"], 1);
    assert_eq!(parts[0]["outcome"], "failed");
    assert_eq!(parts[0]["error_kind"], "restate");
    assert_eq!(parts[0]["stage"], "write");
    assert_eq!(report["summary"]["failed"], failing.len());
    for other in &parts[failing.len()..] {
        assert!(
            matches!(other["outcome"].as_str(), Some("ok" | "container")),
            "{other}"
        );
    }
    // Parts that fail alike rank by how they ran, so the first of them can be either.
    let first = parts[0]["part"].as_u64().unwrap();
    let text = std::fs::read_to_string(dir.path().join("diagnose/report.txt")).unwrap();
    assert!(
        text.contains(&format!("--part {first}")),
        "the text names the part: {text}"
    );
    assert!(result["summary"]
        .as_str()
        .unwrap()
        .contains(&format!("--part {first}")));

    // That part alone fails; the others convert.
    let scratch = tempfile::tempdir().unwrap();
    for (number, _) in &names {
        let output = scratch.path().join(format!("part{number}.sc"));
        let out = dutchman_with(
            &[
                "convert",
                &fixture("product_assembly.FCStd"),
                "--part",
                &number.to_string(),
                "-o",
                output.to_str().unwrap(),
                "--no-verify",
                "--json",
            ],
            &env,
        );
        let result = json_of(&out);
        let is_container = report["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["part"] == *number && p["outcome"] == "container");
        if failing.contains(number) {
            assert_eq!(result["ok"], false, "{result}");
            assert_eq!(result["error"]["kind"], "restate");
        } else if !is_container {
            assert_eq!(result["ok"], true, "part {number}: {result}");
            assert!(output.is_file());
        }
    }
}

#[test]
#[cfg(feature = "freecad")]
fn diagnose_files_never_hold_names_paths_or_the_file_name() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let (report, names) = diagnosed_assembly(dir.path());
    let (_, name) = leaf_part(&report, &names);
    // Fail one part with a message that names it, so a leak through errors would show.
    let secret_dir = tempfile::tempdir().unwrap();
    let out = dutchman_with(
        &[
            "diagnose",
            &fixture("product_assembly.FCStd"),
            "--out",
            secret_dir.path().to_str().unwrap(),
        ],
        &[("DUTCHMAN_TEST_FAIL_MODEL", name.as_str())],
    );
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("report.json"), "{stdout}");
    assert!(stdout.contains("local-key.json"), "{stdout}");
    for shared in ["report.json", "report.txt"] {
        let text =
            std::fs::read_to_string(secret_dir.path().join("diagnose").join(shared)).unwrap();
        for (_, part_name) in &names {
            // Names the words of the report itself could match are not tested.
            if part_name.chars().count() > 5 {
                assert!(
                    !text.contains(part_name.as_str()),
                    "{part_name} in {shared}"
                );
            }
        }
        assert!(!text.contains("product_assembly"), "{shared}");
        assert!(!text.contains("FCStd"), "{shared}");
        assert!(
            !text.contains(secret_dir.path().to_str().unwrap()),
            "{shared}"
        );
        assert!(!text.contains("injected failure"), "{shared}");
    }
    let key = std::fs::read_to_string(secret_dir.path().join("diagnose/local-key.json")).unwrap();
    assert!(key.contains(&name) && key.contains("Do not share"));
    // A second run into the same folder is refused and changes nothing.
    let again = dutchman(&[
        "diagnose",
        &fixture("product_assembly.FCStd"),
        "--out",
        secret_dir.path().to_str().unwrap(),
    ]);
    assert_eq!(again.status.code(), Some(1));
}

// ---- dutchman diagnose --narrow, --same-failure and --make-report ----

/// The fault tests use, on a fixture every build reads: part 1 of the design fails once its
/// history reaches `feature`.
fn narrow_fault(feature: usize) -> String {
    format!("1:feature:{feature}:fail")
}

fn narrow(file: &str, out: &std::path::Path, env: &[(&str, &str)], extra: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_dutchman"));
    command
        .args(["diagnose", "--narrow", file, "--out"])
        .arg(out)
        .args(extra);
    for (key, value) in env {
        command.env(key, value);
    }
    command.test_output().unwrap()
}

fn narrow_result(out: &std::path::Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(out.join("diagnose/narrow.json")).unwrap()).unwrap()
}

/// How many features the history of `onshape-revolve.onshape-bundle` has.
fn history_of_fixture() -> u64 {
    let dir = tempfile::tempdir().unwrap();
    // A fault at the first feature makes the run say how many there are.
    let file = fixture("onshape-revolve.onshape-bundle");
    let fault = narrow_fault(1);
    let out = narrow(
        &file,
        dir.path(),
        &[("DUTCHMAN_DIAGNOSE_TEST_FAULT", &fault)],
        &[],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    narrow_result(dir.path())["features"].as_u64().unwrap()
}

#[test]
fn narrow_finds_the_first_failing_feature_and_says_each_step() {
    let _integration_test = crate::parallel_test();
    let total = history_of_fixture();
    assert!(total >= 2, "the fixture needs a history: {total}");
    let dir = tempfile::tempdir().unwrap();
    let file = fixture("onshape-revolve.onshape-bundle");
    let fault = narrow_fault(2);
    let out = narrow(
        &file,
        dir.path(),
        &[("DUTCHMAN_DIAGNOSE_TEST_FAULT", &fault)],
        &[],
    );
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    for step in 1..=5 {
        assert!(said.contains(&format!("step {step} of 5:")), "{said}");
    }
    let found = narrow_result(dir.path());
    assert_eq!(found["schema"], "dutchman.narrow/1");
    assert_eq!(found["status"], "narrowed");
    assert_eq!(found["part"], 1);
    assert_eq!(found["first_failing_feature"], 2);
    let shared = [
        std::fs::read_to_string(dir.path().join("diagnose/narrow.json")).unwrap(),
        std::fs::read_to_string(dir.path().join("diagnose/signature.json")).unwrap(),
        std::fs::read_to_string(dir.path().join("diagnose/narrow-state.json")).unwrap(),
        std::fs::read_to_string(dir.path().join("diagnose/kit/anonymous.json")).unwrap(),
        std::fs::read_to_string(dir.path().join("diagnose/kit/next-steps.md")).unwrap(),
    ];
    for text in &shared {
        assert!(!text.contains("onshape-revolve"), "{text}");
        assert!(!text.contains(dir.path().to_str().unwrap()), "{text}");
    }
    assert!(shared[4].contains("--same-failure"));
}

#[test]
fn narrow_resumes_after_it_is_killed_without_repeating_finished_trials() {
    let _integration_test = crate::parallel_test();
    let file = fixture("onshape-revolve.onshape-bundle");
    let fault = narrow_fault(2);
    let dir = tempfile::tempdir().unwrap();
    // Dies, as a crash or a reboot would, once two trials are on disk.
    let stopped = narrow(
        &file,
        dir.path(),
        &[
            ("DUTCHMAN_DIAGNOSE_TEST_FAULT", &fault),
            ("DUTCHMAN_NARROW_TEST_ABORT_AFTER", "2"),
        ],
        &[],
    );
    assert!(!stopped.status.success());
    assert!(!dir.path().join("diagnose/narrow.json").exists());
    let state: serde_json::Value = serde_json::from_slice(
        &std::fs::read(dir.path().join("diagnose/narrow-state.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(state["trials"].as_array().unwrap().len(), 2);
    let out = narrow(
        &file,
        dir.path(),
        &[("DUTCHMAN_DIAGNOSE_TEST_FAULT", &fault)],
        &[],
    );
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    assert!(
        said.contains("carrying on from narrow-state.json"),
        "{said}"
    );
    assert!(!said.contains("step 1 of 5"), "{said}");

    let whole = tempfile::tempdir().unwrap();
    assert!(narrow(
        &file,
        whole.path(),
        &[("DUTCHMAN_DIAGNOSE_TEST_FAULT", &fault)],
        &[]
    )
    .status
    .success());
    assert_eq!(narrow_result(dir.path()), narrow_result(whole.path()));

    // Another design in the same folder is refused.
    let other = narrow(&fixture("generated_unit_cube.f3d"), dir.path(), &[], &[]);
    assert!(!other.status.success());
    assert!(String::from_utf8_lossy(&other.stderr).contains("fresh --out"));
}

#[test]
fn narrow_survives_a_feature_that_crashes_or_hangs_the_converter() {
    let _integration_test = crate::parallel_test();
    let file = fixture("onshape-revolve.onshape-bundle");
    // A crash can take a while to end on a loaded machine, as the system saves a core dump.
    for (fault, outcome, limit) in [("crash", "failed", "60"), ("hang", "timed_out", "2")] {
        let dir = tempfile::tempdir().unwrap();
        let fault = format!("1:feature:2:{fault}");
        let out = narrow(
            &file,
            dir.path(),
            &[("DUTCHMAN_DIAGNOSE_TEST_FAULT", &fault)],
            &["--time-limit", limit],
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let found = narrow_result(dir.path());
        assert_eq!(found["first_failing_feature"], 2, "{found}");
        assert_eq!(found["signature"]["error"]["outcome"], outcome, "{found}");
    }
}

#[test]
fn convert_cuts_a_history_at_the_feature_asked_for() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("cut.sc");
    let cut = dutchman(&[
        "convert",
        &fixture("generated_unit_cube.f3d"),
        "--part",
        "1",
        "--stop-at-feature",
        "0",
        "--no-verify",
        "-o",
        output.to_str().unwrap(),
    ]);
    let said =
        String::from_utf8_lossy(&cut.stdout).into_owned() + &String::from_utf8_lossy(&cut.stderr);
    assert!(cut.status.success(), "{said}");
    let past = dutchman(&[
        "convert",
        &fixture("generated_unit_cube.f3d"),
        "--part",
        "1",
        "--stop-at-feature",
        "99",
        "--no-verify",
        "-o",
        output.to_str().unwrap(),
    ]);
    assert!(!past.status.success());
    assert!(String::from_utf8_lossy(&past.stderr).contains("there is no feature 99"));
    // It needs a part to cut.
    let alone = dutchman(&[
        "convert",
        &fixture("generated_unit_cube.f3d"),
        "--stop-at-feature",
        "1",
    ]);
    assert_eq!(alone.status.code(), Some(2));
}

// A synthetic REST bundle decoded into typed design history by cadmpeg. Keep
// the unsupported suffix only when the test needs a partial editable prefix.
#[cfg(feature = "freecad")]
fn editable_history_input(folder: &std::path::Path, partial: bool) -> String {
    use std::io::{Read, Write};
    let source = std::fs::read(fixture("onshape-unsupported.onshape-bundle")).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(source)).unwrap();
    let path = folder.join("history.onshape-bundle");
    let mut output = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for index in 0..archive.len() {
        let mut member = archive.by_index(index).unwrap();
        let name = member.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        if !partial && name.ends_with("/features.json") {
            let mut response: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let features = response["features"].as_array_mut().unwrap();
            assert_eq!(features.len(), 3);
            assert_eq!(features[0]["featureType"], "newSketch");
            assert_eq!(features[1]["featureType"], "extrude");
            features.truncate(2);
            bytes = serde_json::to_vec(&response).unwrap();
        }
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&bytes).unwrap();
    }
    output.finish().unwrap();
    // Fail at the input boundary if this no longer exercises editable history.
    let model = dutchman_core::read(
        dutchman_core::Format::OnshapeBundle,
        &path,
        &mut dutchman_core::Report::default(),
    )
    .unwrap();
    let wire = dutchman_core::ir_wire::to_value(&model.ir).unwrap();
    let features = &wire["model"]["features"];
    assert_eq!(
        features.as_array().unwrap().len(),
        if partial { 3 } else { 2 }
    );
    let kinds: Vec<_> = features
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|feature| {
            feature
                .pointer("/definition/value/kind")
                .and_then(serde_json::Value::as_str)
        })
        .collect();
    assert!(
        kinds.contains(&"sketch") && kinds.contains(&"extrude"),
        "{kinds:?}"
    );
    assert!(model.source_step.is_some());
    path.to_str().unwrap().to_owned()
}

#[test]
#[cfg(feature = "freecad")]
fn an_unchecked_partial_history_names_no_verify_only_when_it_was_passed() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = editable_history_input(dir.path(), true);
    let missing = dir.path().join("no-solidcraft-cli");
    let run = |extra: &[&str]| {
        let output = dir.path().join("cut.sc");
        let mut args = vec![
            "convert",
            &input,
            "-o",
            output.to_str().unwrap(),
            "--replace",
        ];
        args.extend_from_slice(extra);
        let out = dutchman(&args);
        let said = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        said
    };
    let off = run(&["--no-verify"]);
    assert!(off.contains("run again without --no-verify"), "{off}");
    // Checking asked for (no SolidCraft to run it here): the advice never says to drop it.
    let on = run(&["--solidcraft", missing.to_str().unwrap()]);
    assert!(on.contains("SolidCraft checking was on"), "{on}");
    assert!(
        on.contains("STEP export of the same design beside the file"),
        "{on}"
    );
    assert!(!on.contains("--no-verify"), "{on}");
}

#[test]
fn a_design_that_converts_has_nothing_to_narrow() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let out = narrow(&fixture("generated_unit_cube.f3d"), dir.path(), &[], &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(narrow_result(dir.path())["status"], "nothing_to_narrow");
    assert!(!dir.path().join("diagnose/signature.json").exists());
}

#[cfg(feature = "freecad")]
/// Copies the archive `from` to `to` with a comment on it: the same design in different bytes.
fn repack(from: &std::path::Path, to: &std::path::Path) {
    use std::io::{Read, Write};
    let mut archive = zip::ZipArchive::new(std::fs::File::open(from).unwrap()).unwrap();
    let mut copy = zip::ZipWriter::new(std::fs::File::create(to).unwrap());
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    copy.set_comment("rebuilt").unwrap();
    for at in 0..archive.len() {
        let mut member = archive.by_index(at).unwrap();
        let name = member.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        member.read_to_end(&mut bytes).unwrap();
        copy.start_file(name, options).unwrap();
        copy.write_all(&bytes).unwrap();
    }
    copy.finish().unwrap();
}

#[test]
#[cfg(feature = "freecad")]
fn a_small_file_is_checked_and_the_report_gathered_only_when_it_fails_the_same_way() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("results");
    let design = fixture("design_history.FCStd");
    let fault = narrow_fault(2);
    let env = [("DUTCHMAN_DIAGNOSE_TEST_FAULT", fault.as_str())];
    assert!(narrow(&design, &out_dir, &env, &[]).status.success());
    let diagnose = |flag: &str, file: &std::path::Path, env: &[(&str, &str)]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dutchman"));
        command
            .args(["diagnose", flag])
            .arg(file)
            .arg("--out")
            .arg(&out_dir)
            .arg("--json");
        for (key, value) in env {
            command.env(key, value);
        }
        command.test_output().unwrap()
    };

    // The design itself is not a rebuild of it.
    let refused = diagnose("--same-failure", std::path::Path::new(&design), &env);
    assert!(!refused.status.success());

    // A rebuild: the same design, stored differently, so it is a file of its own.
    let small = dir.path().join("small.FCStd");
    repack(std::path::Path::new(&design), &small);

    // Without the fault it converts fine, and there is no report to make.
    let fine = diagnose("--same-failure", &small, &[]);
    assert!(!fine.status.success());
    let verdict = json_of(&fine);
    assert_eq!(verdict["schema"], "dutchman.same-failure/1");
    assert_eq!(verdict["verdict"], "converts_fine", "{verdict}");
    assert!(verdict["summary"].as_str().unwrap().contains("Try again"));
    assert!(!diagnose("--make-report", &small, &[]).status.success());

    // With the fault it fails the same way, and the report can be made.
    let same = diagnose("--same-failure", &small, &env);
    let verdict = json_of(&same);
    assert_eq!(verdict["verdict"], "same", "{verdict}");
    assert!(verdict["summary"]
        .as_str()
        .unwrap()
        .contains("this is the one to send"));
    assert!(same.status.success());
    let made = diagnose("--make-report", &small, &[]);
    assert!(made.status.success());
    let made = json_of(&made);
    assert_eq!(made["schema"], "dutchman.made-report/1");
    let zip = std::fs::File::open(made["paths"]["zip"].as_str().unwrap()).unwrap();
    let zip = zip::ZipArchive::new(zip).unwrap();
    let mut names: Vec<String> = zip
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["anonymous.json", "signature.json", "small.FCStd"]);
}

#[test]
#[cfg(feature = "freecad")]
fn diagnose_stops_a_part_over_its_time_limit_and_carries_on() {
    let _integration_test = crate::parallel_test();
    let clean = tempfile::tempdir().unwrap();
    let (report, names) = diagnosed_assembly(clean.path());
    let (target, _) = leaf_part(&report, &names);
    let dir = tempfile::tempdir().unwrap();
    let started = std::time::Instant::now();
    // Far above any real part's time, even on a slow shared runner, so only the hang (an
    // hour) reaches it: with 1 s, a busy Windows runner timed out a real part too.
    let limit = 15;
    let out = dutchman_with(
        &[
            "diagnose",
            &fixture("product_assembly.FCStd"),
            "--out",
            dir.path().to_str().unwrap(),
            "--time-limit",
            &limit.to_string(),
        ],
        &[("DUTCHMAN_DIAGNOSE_TEST_FAULT", &format!("{target}:hang"))],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The hang would have lasted an hour.
    assert!(started.elapsed() < std::time::Duration::from_secs(120));
    let report = diagnose_report(dir.path());
    let parts = report["parts"].as_array().unwrap();
    assert_eq!(parts[0]["part"], target);
    assert_eq!(parts[0]["outcome"], "timed_out");
    assert_eq!(parts[0]["stage"], "map");
    assert!(parts[0]["time_ms"].as_u64().unwrap() >= limit * 1000);
    assert_eq!(report["summary"]["timed_out"], 1, "{report}");
    assert_eq!(report["summary"]["restarts"], 1);
    assert_eq!(report["summary"]["not_run"], 0);
    assert_eq!(report["limits"]["time_limit_s"], limit as f64);
    // Every other part still got its turn after the converter was started again.
    assert!(parts[1..]
        .iter()
        .all(|p| matches!(p["outcome"].as_str(), Some("ok" | "container"))));
}

#[test]
#[cfg(feature = "freecad")]
fn diagnose_survives_a_part_that_crashes_the_converter() {
    let _integration_test = crate::parallel_test();
    let clean = tempfile::tempdir().unwrap();
    let (report, names) = diagnosed_assembly(clean.path());
    let (target, _) = leaf_part(&report, &names);
    let dir = tempfile::tempdir().unwrap();
    let out = dutchman_with(
        &[
            "diagnose",
            &fixture("product_assembly.FCStd"),
            "--out",
            dir.path().to_str().unwrap(),
        ],
        &[("DUTCHMAN_DIAGNOSE_TEST_FAULT", &format!("{target}:crash"))],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = diagnose_report(dir.path());
    assert_eq!(report["parts"][0]["part"], target);
    assert_eq!(report["parts"][0]["outcome"], "failed");
    assert_eq!(report["parts"][0]["error_kind"], "crash");
    assert_eq!(report["summary"]["restarts"], 1);
    assert_eq!(report["summary"]["not_run"], 0);
}

#[test]
#[cfg(feature = "freecad")]
fn convert_part_refuses_a_number_the_design_does_not_have() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let out = dutchman(&[
        "convert",
        &fixture("product_assembly.FCStd"),
        "--part",
        "99",
        "-o",
        dir.path().join("x.sc").to_str().unwrap(),
        "--no-verify",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("there is no part 99"), "{stderr}");
    assert!(stderr.contains("numbered 1 to"), "{stderr}");
    assert!(!dir.path().join("x.sc").exists());
    let out = dutchman(&[
        "convert",
        &fixture("product_assembly.FCStd"),
        "--with-children",
    ]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
#[cfg(feature = "freecad")]
fn a_conversion_the_machine_cannot_finish_stops_early_naming_the_largest_parts() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("x.sc");
    let clean = tempfile::tempdir().unwrap();
    let (report, names) = diagnosed_assembly(clean.path());
    let (leaf, _) = leaf_part(&report, &names);
    let leaf = leaf.to_string();
    let args = [
        "convert",
        &fixture("product_assembly.FCStd"),
        "-o",
        output.to_str().unwrap(),
        "--no-verify",
        "--preset",
        "full",
    ];
    // The design holds 12 GB once read and 2 GB are free.
    let env = [("DUTCHMAN_TEST_MEMORY", "12000000000,1000000000")];
    let out = dutchman_with(&args, &env);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("this conversion needs about 1.8 GB more memory and 1.0 GB are free"),
        "{stderr}"
    );
    assert!(stderr.contains("are the largest"), "{stderr}");
    assert!(stderr.contains("dutchman diagnose"), "{stderr}");
    assert!(stderr.contains("--part N"), "{stderr}");
    assert!(!output.exists());
    // The override converts anyway; so does converting one part.
    let mut forced = args.to_vec();
    forced.push("--no-memory-check");
    assert!(dutchman_with(&forced, &env).status.success());
    let mut one = args.to_vec();
    one.extend(["--part", leaf.as_str()]);
    assert!(dutchman_with(&one, &env).status.success());
}

#[test]
#[cfg(feature = "freecad")]
fn repro_follows_a_diagnose_report_to_the_failing_part() {
    let _integration_test = crate::parallel_test();
    let clean = tempfile::tempdir().unwrap();
    let (report, names) = diagnosed_assembly(clean.path());
    let (_, name) = leaf_part(&report, &names);
    let env = [("DUTCHMAN_TEST_FAIL_MODEL", name.as_str())];
    let dir = tempfile::tempdir().unwrap();
    let out = dutchman_with(
        &[
            "diagnose",
            &fixture("product_assembly.FCStd"),
            "--out",
            dir.path().to_str().unwrap(),
        ],
        &env,
    );
    assert!(out.status.success());
    // Parts that share a name fail together; the first ranked is the one repro follows.
    let target = diagnose_report(dir.path())["parts"][0]["part"]
        .as_u64()
        .unwrap();
    // The report in --out is found; so is one named with --from-diagnose.
    let out = dutchman_with(
        &[
            "repro",
            &fixture("product_assembly.FCStd"),
            "--out",
            dir.path().to_str().unwrap(),
            "--json",
        ],
        &env,
    );
    let result = json_of(&out);
    assert_eq!(result["anonymous"]["status"], "failure", "{result}");
    assert_eq!(result["anonymous"]["narrowing"]["from_diagnose"], true);
    assert_eq!(result["anonymous"]["narrowing"]["path"][0]["unit"], "part");
    assert_eq!(
        result["anonymous"]["narrowing"]["path"][0]["ordinal"],
        target
    );
    let steps = std::fs::read_to_string(dir.path().join("kit/next-steps.md")).unwrap();
    assert!(steps.contains(&format!("part {target} of")), "{steps}");
    let shared = result["anonymous"].to_string() + &steps;
    assert!(
        !shared.contains(&name) || name.chars().count() <= 5,
        "{shared}"
    );
    let elsewhere = tempfile::tempdir().unwrap();
    let out = dutchman_with(
        &[
            "repro",
            &fixture("product_assembly.FCStd"),
            "--out",
            elsewhere.path().join("kit-here").to_str().unwrap(),
            "--from-diagnose",
            dir.path().to_str().unwrap(),
            "--json",
        ],
        &env,
    );
    assert_eq!(
        json_of(&out)["anonymous"]["narrowing"]["path"][0]["ordinal"],
        target
    );
    // A folder with no report is refused.
    let out = dutchman(&[
        "repro",
        &fixture("product_assembly.FCStd"),
        "--out",
        elsewhere.path().join("another").to_str().unwrap(),
        "--from-diagnose",
        elsewhere.path().to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn convert_explains_folder_inputs_and_suggests_convert_all() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    // A folder named like a native file must still take the project route.
    let input = dir.path().join("my project.f3d");
    std::fs::create_dir(&input).unwrap();
    std::fs::copy(fixture("generated_unit_cube.f3d"), input.join("cube.f3d")).unwrap();
    for (index, output_option) in [None, Some("-o"), Some("--output"), Some("")]
        .into_iter()
        .enumerate()
    {
        let output = dir.path().join(format!("output {index}"));
        let mut args = vec!["convert", input.to_str().unwrap(), "--json", "--no-verify"];
        if let Some(option) = output_option {
            if !option.is_empty() {
                args.push(option);
            }
            args.push(output.to_str().unwrap());
        }
        let result = dutchman(&args);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{stderr}");
        assert!(
            stderr.contains(&format!("{} is a folder", input.display())),
            "{stderr}"
        );
        assert!(
            stderr.contains("dutchman convert-all with the same input and options"),
            "{stderr}"
        );
        assert!(stderr.contains("--out-dir"), "{stderr}");
        assert!(!stderr.contains("Is a directory"), "{stderr}");
        assert!(!stderr.contains("os error"), "{stderr}");
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["schema"], "dutchman.convert-all/1");
        assert_eq!(report["converted"], 1);
        if output_option.is_some() {
            assert!(output.join("cube.sc").is_file());
        }
    }
}

#[test]
fn folders_and_zips_convert_with_automatic_sibling_output_folders() {
    let _integration_test = crate::parallel_test();
    use serde_json::Value;
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let bytes = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    std::fs::write(project.join("cube.f3d"), &bytes).unwrap();
    for (args, output) in [
        (
            vec![
                "convert",
                project.to_str().unwrap(),
                "--json",
                "--no-verify",
            ],
            "project (SolidCraft)",
        ),
        (
            vec![project.to_str().unwrap(), "--json", "--no-verify"],
            "project (SolidCraft 2)",
        ),
    ] {
        let result = dutchman(&args);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let report: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["schema"], "dutchman.convert-all/1");
        assert_eq!(report["converted"], 1);
        assert!(dir.path().join(output).join("cube.sc").is_file());
    }
    let archive = dir.path().join("archive.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
    zip.start_file("cube.f3d", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&bytes).unwrap();
    zip.finish().unwrap();
    let result = dutchman(&[archive.to_str().unwrap(), "--json", "--no-verify"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["converted"], 1);
    assert!(dir
        .path()
        .join("archive (SolidCraft)/archive/cube.sc")
        .is_file());
}

#[test]
fn history_check_skips_for_low_memory_but_off_and_force_remain_explicit() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("cube.sc");
    let input = memory_budget_cube(dir.path());
    let (memory, available) = memory_between_conversion_and_check(&input);
    let env = [("DUTCHMAN_TEST_MEMORY", memory.as_str())];
    let args = [
        "convert",
        &input,
        "-o",
        output.to_str().unwrap(),
        "--solidcraft-version",
        "0.53.2",
        "--json",
    ];
    let out = dutchman_with(&args, &env);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = json_of(&out);
    assert!(output.is_file());
    let needed = dutchman::stop::history_check_bytes(
        std::path::Path::new(&input),
        &dutchman::ConvertOptions::default(),
    )
    .unwrap();
    assert_eq!(report["history_check_skipped"]["needed_bytes"], needed);
    assert_eq!(
        report["history_check_skipped"]["available_bytes"],
        available
    );
    let reason = report["history_check_skipped"]["reason"].as_str().unwrap();
    assert_eq!(
        reason,
        dutchman::stop::history_check_message(needed, available)
    );
    assert!(dutchman::present::outcome(&report).contains(reason));
    for flags in [
        vec!["--no-verify"],
        vec!["--no-memory-check", "--no-verify"],
        vec!["--no-memory-check"],
    ] {
        let mut selected = args.to_vec();
        selected.extend(flags);
        let out = dutchman_with(&selected, &env);
        assert!(out.status.success());
        assert!(json_of(&out).get("history_check_skipped").is_none());
    }
    // The shared batch path also skips each input independently.
    let out = dutchman_with(
        &[
            "convert-all",
            &input,
            "--out-dir",
            dir.path().to_str().unwrap(),
            "--solidcraft-version",
            "0.53.2",
            "--json",
        ],
        &env,
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(json_of(&out)["results"][0]["history_check_skipped"].is_object());
}

#[test]
#[cfg(feature = "freecad")]
fn verification_memory_limits_do_not_change_the_editable_archive() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("history.sc");
    // Keep the unsupported third feature so cutting after the extrusion is a real cut.
    let input = editable_history_input(dir.path(), true);
    let (memory, _) = memory_between_conversion_and_check(&input);
    let out = dutchman_without_solidcraft(
        &[
            "convert",
            &input,
            "-o",
            output.to_str().unwrap(),
            "--solidcraft-version",
            "0.53.2",
            "--part",
            "1",
            "--stop-at-feature",
            "2",
            "--json",
        ],
        &[("DUTCHMAN_TEST_MEMORY", memory.as_str())],
    );
    assert!(
        out.status.success(),
        "{:?}\n{}\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report = json_of(&out);
    // The cut makes the kept history a partial one, whose check the memory limit skipped.
    assert_eq!(report["verification"]["status"], "partial");
    let reason = report["verification"]["reason"].as_str().unwrap();
    assert!(
        reason.contains("cut on request") && reason.contains("History check skipped"),
        "{reason}"
    );
    assert!(report["history_check_skipped"].is_object());
    assert!(report["history"]["mapped"].as_u64().unwrap() > 0);
    let ample = dir.path().join("ample.sc");
    let checked = dutchman_without_solidcraft(
        &[
            "convert",
            &input,
            "-o",
            ample.to_str().unwrap(),
            "--solidcraft-version",
            "0.53.2",
            "--part",
            "1",
            "--stop-at-feature",
            "2",
            "--json",
        ],
        &[("DUTCHMAN_TEST_MEMORY", "64000000000,64000000000")],
    );
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    assert_eq!(
        std::fs::read(&output).unwrap(),
        std::fs::read(&ample).unwrap()
    );
}

#[test]
#[cfg(feature = "freecad")]
fn automatic_assembly_workers_use_the_synthetic_free_memory_budget() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("assembly.sc");
    let out = dutchman_with(
        &[
            "convert",
            &fixture("product_assembly.FCStd"),
            "-o",
            output.to_str().unwrap(),
            "--no-verify",
            "--solidcraft-version",
            "0.53.2",
            "--json",
        ],
        &[("DUTCHMAN_TEST_MEMORY", "100000000,500000000")],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = json_of(&out);
    assert_eq!(report["threads"]["requested"], 0);
    assert_eq!(report["threads"]["used"], 1);
    assert!(report.get("history_check_skipped").is_none());
}

#[test]
fn report_previews_a_converted_result_and_refuses_unconfirmed_sending() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("converted-report");
    let folder_text = folder.to_str().unwrap();
    let output = dutchman(&[
        "report",
        "--folder",
        folder_text,
        "--report-id",
        "f0123456789abcdef",
        "--source-format",
        "f3d",
        "--signature",
        "converted-with-problem",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let preview: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(preview["signature"], "converted-with-problem");
    assert_eq!(preview["default_choice"], "summary");
    assert_eq!(preview["bundle_available"], false);
    assert_eq!(preview["metadata"]["consent"]["choice"], "summary");
    assert_eq!(preview["metadata"]["consent"]["public_test"], false);
    assert!(preview["metadata"].get("description").is_none());
    assert!(!String::from_utf8_lossy(&output.stdout).contains(folder_text));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("claim_secret"));
    assert!(folder.join("prepared.json").exists());
    assert!(!folder.join("submission.json").exists());
    let reopened = dutchman(&["report", "--folder", folder_text]);
    assert!(reopened.status.success());
    let reopened: serde_json::Value = serde_json::from_slice(&reopened.stdout).unwrap();
    assert_eq!(reopened["metadata"], preview["metadata"]);
    let refused = dutchman(&["report", "--folder", folder_text, "--send-summary"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(!folder.join("submission.json").exists());
}

#[test]
fn verbose_asks_for_plain_progress_lines_off_a_terminal() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("verbose.sc");
    let out = dutchman(&[
        "convert",
        "--no-verify",
        "--verbose",
        &fixture("generated_unit_cube.f3d"),
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("s elapsed"), "{stderr}");
}

#[test]
fn convert_all_warns_about_a_missing_argument_that_looks_like_an_output_folder() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("cube.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    let wanted = dir.path().join("Converted");
    let out = dutchman(&[
        "convert-all",
        "--no-verify",
        input.to_str().unwrap(),
        wanted.to_str().unwrap(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let warning = format!(
        "dutchman: {} does not exist; every positional argument is an input",
        wanted.display()
    );
    assert!(stderr.contains(&warning), "{stderr}");
    assert!(stderr.contains("--out-dir"), "{stderr}");
    // The missing input is still reported as before.
    assert_eq!(out.status.code(), Some(1));
    assert!(!wanted.exists());
    assert!(dir.path().join("cube (SolidCraft)/dutchman.log").is_file());
}

#[test]
fn convert_all_help_says_every_positional_is_an_input() {
    let _integration_test = crate::parallel_test();
    let out = dutchman(&["convert-all", "--help"]);
    let help = String::from_utf8_lossy(&out.stdout);
    assert!(help.contains("Every"), "{help}");
    assert!(help.contains("--out-dir for the output folder"), "{help}");
}

#[test]
fn convert_writes_the_anonymous_report_of_one_file() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("one.sc");
    let anon = dir.path().join("anon.json");
    let key = dir.path().join("key.json");
    let input = fixture("generated_unit_cube.f3d");
    let out = dutchman(&[
        "convert",
        "--no-verify",
        "--report-anon",
        anon.to_str().unwrap(),
        "--report-key",
        key.to_str().unwrap(),
        &input,
        output.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("anonymous report written to"), "{stderr}");
    assert!(stderr.contains("the salt "), "{stderr}");
    let text = std::fs::read_to_string(&anon).unwrap();
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["schema"], "dutchman.report-anon/1");
    assert_eq!(report["totals"]["files"], 1);
    assert_eq!(report["totals"]["converted"], 1);
    assert!(!text.contains("generated_unit_cube"), "{text}");
    assert!(!text.contains(dir.path().to_str().unwrap()), "{text}");
    let key: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&key).unwrap()).unwrap();
    assert_eq!(key["files"].as_object().unwrap().len(), 1);
}

#[test]
fn investigate_writes_a_summary_with_nothing_from_the_design_and_sends_nothing_unasked() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Private Client 5521");
    std::fs::create_dir_all(&folder).unwrap();
    let input = folder.join("Secret Widget 9137.f3d");
    std::fs::copy(fixture("container_metadata_only.f3d"), &input).unwrap();
    let out = dir.path().join("Scratch Area 8810");
    let args = [
        "investigate",
        input.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
        "--no-compare",
        "--json",
    ];
    // No terminal and no answer given: nothing is sent and nothing is asked.
    let output = dutchman(&args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["schema"], "dutchman.investigate/1");
    assert_eq!(result["sent"], false);
    assert_eq!(result["asked"], false);
    assert_eq!(result["report"], "converted");
    let summary = std::fs::read_to_string(out.join("summary.md")).unwrap();
    assert!(summary.contains("- Outcome: failed"), "{summary}");
    assert!(summary.starts_with("# Dutchman investigation\n\nDutchman could not"));
    assert!(summary.contains("Next, review the failure below with your AI"));
    assert!(summary.len() <= 16 * 1024);
    for internal in [
        "DecodeError",
        "Unsupported(",
        "feature_id",
        "entity_id",
        "0x",
    ] {
        assert!(!summary.contains(internal), "{internal} in {summary}");
    }
    for private in [
        "Secret",
        "Widget",
        "9137",
        "Private",
        "Client",
        "5521",
        "Scratch",
        "8810",
        dir.path().to_str().unwrap(),
    ] {
        assert!(!summary.contains(private), "{private} in:\n{summary}");
    }
    assert!(out.join("local-key.json").is_file());
    // Answered no in advance: the earlier summary is reused, still nothing sent.
    let mut no = args.to_vec();
    no.push("--no-send");
    let output = dutchman(&no);
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["sent"], false);
    assert_eq!(
        std::fs::read_to_string(out.join("summary.md")).unwrap(),
        summary
    );
    // Both answers at once are refused.
    let mut both = no.clone();
    both.push("--yes");
    assert_eq!(dutchman(&both).status.code(), Some(2));
}

#[test]
fn stand_up_cli_flags_control_occurrence_transform() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = fixture("generated_unit_cube.f3d");
    let output_default = dir.path().join("default.sc");
    let output_stand_up = dir.path().join("stand_up.sc");
    let output_no_stand_up = dir.path().join("no_stand_up.sc");

    let res = dutchman(&["convert", &input, output_default.to_str().unwrap()]);
    assert!(res.status.success());
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&output_default).unwrap()).unwrap();
    let doc_file = archive.by_name("document.json").unwrap();
    let doc: serde_json::Value = serde_json::from_reader(doc_file).unwrap();
    assert_eq!(
        doc["occurrences"][0]["transform"],
        serde_json::json!([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    );

    let res_stand_up = dutchman(&[
        "convert",
        "--stand-up",
        &input,
        output_stand_up.to_str().unwrap(),
    ]);
    assert!(res_stand_up.status.success());
    let mut archive_su =
        zip::ZipArchive::new(std::fs::File::open(&output_stand_up).unwrap()).unwrap();
    let doc_file_su = archive_su.by_name("document.json").unwrap();
    let doc_su: serde_json::Value = serde_json::from_reader(doc_file_su).unwrap();
    assert_eq!(
        doc_su["occurrences"][0]["transform"],
        serde_json::json!([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    );

    let res2 = dutchman(&[
        "convert",
        "--no-stand-up",
        &input,
        output_no_stand_up.to_str().unwrap(),
    ]);
    assert!(res2.status.success());
    let mut archive2 =
        zip::ZipArchive::new(std::fs::File::open(&output_no_stand_up).unwrap()).unwrap();
    let doc_file2 = archive2.by_name("document.json").unwrap();
    let doc2: serde_json::Value = serde_json::from_reader(doc_file2).unwrap();
    assert_eq!(
        doc2["occurrences"][0]["transform"],
        serde_json::json!([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    );
}

/// Converts the unit cube from an export folder whose manifest says `up_axis`, with `flags`,
/// and gives the written transform with the JSON report.
fn export_orientation(
    up_axis: serde_json::Value,
    flags: &[&str],
) -> (serde_json::Value, serde_json::Value) {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("Cube v1.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
    let mut entry = serde_json::json!({
        "id": "urn:x:cube", "name": "Cube", "version": 1,
        "files": [{"path": "Cube v1.f3d"}], "references": [],
    });
    if !up_axis.is_null() {
        entry["up_axis"] = up_axis;
    }
    std::fs::write(
        dir.path().join("manifest.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema": "cad-export-manifest/1", "entries": [entry]
        }))
        .unwrap(),
    )
    .unwrap();
    let output = dir.path().join("cube.sc");
    let mut args = vec!["convert", "--json"];
    args.extend_from_slice(flags);
    args.push(input.to_str().unwrap());
    args.push(output.to_str().unwrap());
    let res = dutchman(&args);
    assert!(res.status.success());
    let report = json_of(&res);
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
    let doc: serde_json::Value =
        serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
    (doc["occurrences"][0]["transform"].clone(), report)
}

#[test]
fn up_axis_is_automatic_and_the_flags_override_it() {
    let _integration_test = crate::parallel_test();
    let identity = serde_json::json!([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let stood = serde_json::json!([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);
    let (transform, report) = export_orientation(serde_json::json!("y"), &[]);
    assert_eq!(transform, stood);
    assert_eq!(report["up_axis"]["found"], "y");
    assert_eq!(report["up_axis"]["origin"], "export_manifest");
    assert_eq!(report["up_axis"]["applied"], "stood_up");
    assert_eq!(
        report["up_axis"]["summary"],
        "Stood up: the export says this design is Y-up"
    );
    let (transform, report) = export_orientation(serde_json::json!("z"), &[]);
    assert_eq!(transform, identity);
    assert_eq!(report["up_axis"]["applied"], "kept_axes");
    let (transform, report) = export_orientation(serde_json::Value::Null, &[]);
    assert_eq!(transform, identity);
    assert_eq!(report["up_axis"]["found"], "unknown");
    assert!(report["up_axis"]["summary"]
        .as_str()
        .unwrap()
        .starts_with("Kept the file's axes: up axis unknown"));
    // The flags win over what the export says.
    assert_eq!(
        export_orientation(serde_json::json!("z"), &["--stand-up"]).0,
        stood
    );
    assert_eq!(
        export_orientation(serde_json::json!("y"), &["--keep-axes"]).0,
        identity
    );
    assert_eq!(
        export_orientation(serde_json::json!("y"), &["--no-stand-up"]).0,
        identity
    );
    // Both at once are refused.
    let both = dutchman(&["convert", "--stand-up", "--keep-axes", "a.f3d", "b.sc"]);
    assert_eq!(both.status.code(), Some(2));
}

/// The mark a design carries is not disturbed by SolidCraft opening it, and a design SolidCraft
/// saved is no longer Dutchman's to replace. Skipped where there is no SolidCraft CLI.
#[test]
fn the_mark_survives_a_solidcraft_save() {
    let _integration_test = crate::parallel_test();
    let cli = std::env::var_os("SOLIDCRAFT_CLI").unwrap_or_else(|| "solidcraft-cli".into());
    if Command::new(&cli).arg("--help").test_output().is_err() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cube = fixture("synthetic_cube.ipt");
    let design = dir.path().join("cube.sc");
    let out = dutchman(&["convert", "--no-verify", &cube, design.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    let mark = dutchman::mark::read(&design).unwrap();
    assert!(mark.untouched);
    assert!(dutchman::mark::made_from(
        &design,
        std::path::Path::new(&cube)
    ));
    let saved = dir.path().join("saved.sc");
    let run = Command::new(&cli)
        .args([
            "run",
            "--in",
            design.to_str().unwrap(),
            "--save",
            saved.to_str().unwrap(),
            "--quiet",
        ])
        .test_output()
        .unwrap();
    if !run.status.success() {
        return;
    }
    // SolidCraft opens the marked design without a word about it.
    let opened = Command::new(&cli)
        .args(["eval", design.to_str().unwrap(), "--quiet"])
        .test_output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&opened.stdout),
        String::from_utf8_lossy(&opened.stderr)
    );
    assert!(!said.contains("newer SolidCraft"), "{said}");
    assert!(!said.to_lowercase().contains("warning"), "{said}");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(!said.contains("newer SolidCraft"), "{said}");
    // Where SolidCraft keeps the mark it says the document changed; where it drops it, the
    // design has no mark. Either way it is no longer Dutchman's to replace.
    if let Some(after) = dutchman::mark::read(&saved) {
        assert_eq!(after.source_path_sha256, mark.source_path_sha256);
        assert!(!after.untouched);
    }
    assert!(!dutchman::mark::made_from(
        &saved,
        std::path::Path::new(&cube)
    ));
}

/// A design with no mark (an older Dutchman's, or one made by hand) is never replaced, and the
/// new one says why it was numbered.
#[test]
fn a_design_without_a_mark_is_kept_and_the_note_says_why() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let cube = fixture("synthetic_cube.ipt");
    let design = dir.path().join("cube.sc");
    std::fs::write(&design, b"made before Dutchman marked its designs").unwrap();
    let out = dutchman(&["convert", "--no-verify", &cube, design.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        std::fs::read(&design).unwrap(),
        b"made before Dutchman marked its designs"
    );
    assert!(dir.path().join("cube (2).sc").is_file());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(
            "cube.sc already existed and wasn't made from this file, so saved as cube (2).sc. \
             cube.sc was left untouched; to replace it, run again with --force, or write \
             elsewhere with -o PATH"
        ),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The same source converted again replaces its own earlier design in place.
#[test]
fn converting_the_same_file_again_replaces_its_own_design() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let cube = fixture("synthetic_cube.ipt");
    let design = dir.path().join("cube.sc");
    let mut previous = Vec::new();
    for _ in 0..3 {
        if design.exists() {
            previous.push(std::fs::read(&design).unwrap());
        }
        let out = dutchman(&["convert", "--no-verify", &cube, design.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(0));
    }
    assert!(!dir.path().join("cube (2).sc").exists());
    let kept = std::fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".replaced-")
        })
        .count();
    assert_eq!(kept, 2, "each replaced design is kept beside the new one");
    let mut backups: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(Result::unwrap)
        .filter(|entry| entry.file_name().to_string_lossy().contains(".replaced-"))
        .map(|entry| std::fs::read(entry.path()).unwrap())
        .collect();
    backups.sort();
    previous.sort();
    assert_eq!(
        backups, previous,
        "replacement preserves every previous design's bytes"
    );
}

#[test]
fn board_bodies_flag_is_documented() {
    let _integration_test = crate::parallel_test();
    let output = dutchman(&["convert", "--help"]);
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--board-bodies <MODE>"), "{help}");
    assert!(help.contains("standard"), "{help}");
}

/// Owner-supplied synthetic KiCad 10 board and PR #200 module, kept outside the repository.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs the supplied module build, synthetic board and installed KiCad library"]
fn models_supplied_module_conversion() {
    let _integration_test = crate::parallel_test();
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let sample = PathBuf::from(std::env::var_os("DUTCHMAN_SAMPLE_ROOT").unwrap());
    let sample = if sample.is_absolute() {
        sample
    } else {
        workspace.join(sample)
    };
    let output = workspace.join("out");
    std::fs::create_dir_all(&output).unwrap();
    let data = tempfile::tempdir().unwrap();
    let bin = data.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let cli = bin.join("dutchman");
    {
        let _publication = EXECUTABLE_PUBLICATION.lock().unwrap();
        std::fs::copy(
            sample.join("dutchman-electronics-linux-x86_64"),
            bin.join("dutchman-electronics"),
        )
        .unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_dutchman"), &cli).unwrap();
    }
    let models_dir = std::env::var_os("DUTCHMAN_SAMPLE_MODELS_DIR");
    let mut command = Command::new(cli);
    command.env_remove("DUTCHMAN_MODELS_DIR").args([
        "convert",
        "--json",
        "--quiet",
        "--no-verify",
        "--no-memory-check",
        "--solidcraft-version",
        "0.52.0",
        "--replace",
    ]);
    if let Some(folder) = &models_dir {
        command.arg("--models-dir").arg(folder);
    }
    let converted = command
        .arg(sample.join("user-like.kicad_pcb"))
        .arg(output.join("user-like.solidcraft"))
        .test_output()
        .unwrap();
    std::fs::write(output.join("user-like.json"), &converted.stdout).unwrap();
    assert!(
        converted.status.success(),
        "{}",
        String::from_utf8_lossy(&converted.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&converted.stdout).unwrap();
    assert_eq!(report["board_bodies"], "file");
    assert_eq!(
        report["board_model_sources"][if models_dir.is_some() {
            "user"
        } else {
            "kicad"
        }],
        7
    );
    assert_eq!(report["board_model_sources"]["standard"], 0);
    assert_eq!(report["board_model_sources"]["missing"], 0);
    assert!(output.join("user-like.solidcraft").is_file());
}

#[test]
fn a_folder_run_keeps_its_activity_log_beside_dutchman_log_only_when_asked() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let design = project.join("cube.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &design).unwrap();
    let run = |out_dir: &std::path::Path, asked: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dutchman"));
        command
            .env("DUTCHMAN_NO_TRASH", "1")
            .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none")
            .env_remove("DUTCHMAN_ACTIVITY_LOG")
            .env_remove("DUTCHMAN_FEATURE_ACTIVITY_LOG");
        if asked {
            command.env("DUTCHMAN_FEATURE_ACTIVITY_LOG", "1");
        }
        let out = command
            .args(["convert-all", "--json", "--no-verify", "--out-dir"])
            .arg(out_dir)
            .arg(&project)
            .test_output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
    };

    let off = dir.path().join("off");
    run(&off, false);
    assert!(off.join("dutchman.log").is_file());
    assert!(!off.join("activity.log").exists());

    let on = dir.path().join("on");
    run(&on, true);
    let activity = std::fs::read_to_string(on.join("activity.log")).unwrap();
    let has = |kind: &str, ending: &str| {
        activity
            .lines()
            .any(|line| line.contains(&format!(" {kind}: ")) && line.ends_with(ending))
    };
    assert!(
        has("process start", ") to convert the design"),
        "{activity}"
    );
    assert!(
        has("process end", ") to convert the design: exit code 0"),
        "{activity}"
    );
    assert!(has("file read", "cube.f3d"), "{activity}");
    assert!(has("file write", "cube.sc"), "{activity}");
    assert!(has("file write", "dutchman.log"), "{activity}");
}

#[test]
fn convert_writes_the_synthetic_fusion_sketch_only_fixture() {
    let _integration_test = crate::parallel_test();
    let output = scratch("sketch-only.solidcraft");
    let converted = dutchman(&[
        "convert",
        "--no-verify",
        &fixture("design_sketch_constraints.f3d"),
        output.to_str().unwrap(),
    ]);
    assert!(converted.status.success(), "{converted:?}");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let document: serde_json::Value =
        serde_json::from_reader(archive.by_name("document.json").unwrap()).unwrap();
    assert!(document["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["type"] == "sketch"));
    assert!(!document["features"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["type"] == "import"));
}

// Set temp variables only on the child; parallel tests retain their own temp roots.
fn conversion_temp_cleanup(batch: bool, broken: bool) {
    let root = tempfile::tempdir().unwrap();
    let temp = root.path().join("system-temp");
    std::fs::create_dir(&temp).unwrap();
    let input = root.path().join("input");
    std::fs::create_dir(&input).unwrap();
    let design = input.join("cube.f3d");
    std::fs::copy(fixture("generated_unit_cube.f3d"), &design).unwrap();
    let failed = input.join("broken.f3d");
    if broken || batch {
        std::fs::write(&failed, b"not a design").unwrap();
    }
    let output = root.path().join("output.sc");
    let mut command = Command::new(env!("CARGO_BIN_EXE_dutchman"));
    command
        .env("TMPDIR", &temp)
        .env("TMP", &temp)
        .env("TEMP", &temp)
        .env("DUTCHMAN_NO_TRASH", "1")
        .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none");
    if batch {
        command
            .args(["convert-all", "--json", "--jobs", "2", "--out-dir"])
            .arg(root.path().join("outputs"))
            .arg(&input);
    } else {
        command.args(["convert", "--json"]);
        command
            .arg(if broken { &failed } else { &design })
            .arg(&output);
    }
    let result = command.test_output().unwrap();
    assert_eq!(result.status.success(), !broken && !batch, "{result:?}");
    let report = json_of(&result);
    if batch {
        assert_eq!(report["converted"], 1, "{report}");
        assert_eq!(report["failed"], 1, "{report}");
    } else {
        assert_eq!(report["ok"], !broken, "{report}");
        assert_eq!(output.is_file(), !broken);
    }
    let remaining: Vec<_> = std::fs::read_dir(&temp)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert!(
        remaining.is_empty(),
        "temporary folders left: {remaining:?}"
    );
}

#[test]
fn temporary_folders_are_removed_after_successful_convert() {
    let _integration_test = crate::parallel_test();
    conversion_temp_cleanup(false, false);
}

#[test]
fn temporary_folders_are_removed_after_failed_convert() {
    let _integration_test = crate::parallel_test();
    conversion_temp_cleanup(false, true);
}

#[test]
fn temporary_folders_are_removed_after_convert_all() {
    let _integration_test = crate::parallel_test();
    conversion_temp_cleanup(true, false);
}

// Unix CI covers Linux and macOS without Windows symlink privilege requirements.
#[cfg(unix)]
fn symlink_command(args: &[&str]) -> std::io::Result<Output> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dutchman"))
        .env("DUTCHMAN_NO_TRASH", "1")
        .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .test_spawn()
        .unwrap();
    // Drain both pipes while waiting: progress can fill stderr before the child exits.
    let drain = |mut pipe: Box<dyn std::io::Read + Send>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes).map(|_| bytes)
        })
    };
    let stdout = drain(Box::new(child.stdout.take().unwrap()));
    let stderr = drain(Box::new(child.stderr.take().unwrap()));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            child.kill()?;
            timed_out = true;
            break child.wait()?;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let output = Output {
        status,
        stdout: stdout.join().unwrap()?,
        stderr: stderr.join().unwrap()?,
    };
    if timed_out {
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("symlink input did not finish: {output:?}"),
        ))
    } else {
        Ok(output)
    }
}

#[cfg(unix)]
#[test]
fn symlink_inputs_follow_explicit_files_and_folders() {
    let _integration_test = crate::parallel_test();
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("project");
    std::fs::create_dir(&folder).unwrap();
    std::fs::copy(fixture("generated_unit_cube.f3d"), folder.join("cube.f3d")).unwrap();
    let file_link = root.path().join("linked.f3d");
    symlink(folder.join("cube.f3d"), &file_link).unwrap();
    let folder_link = root.path().join("linked-project");
    symlink(&folder, &folder_link).unwrap();
    // Recursive searches must skip directory cycles and file links found inside a folder.
    symlink(&folder, folder.join("cycle")).unwrap();
    symlink("cube.f3d", folder.join("duplicate.f3d")).unwrap();
    symlink("missing.f3d", folder.join("dangling.f3d")).unwrap();
    for command in ["convert", "convert-all"] {
        for (index, input) in [&file_link, &folder_link].into_iter().enumerate() {
            let output = root.path().join(format!("{command}-{index}"));
            let single = output.with_extension("sc");
            let args = if command == "convert" {
                vec![
                    command,
                    "--json",
                    "--no-verify",
                    input.to_str().unwrap(),
                    if index == 0 {
                        single.to_str().unwrap()
                    } else {
                        output.to_str().unwrap()
                    },
                ]
            } else {
                vec![
                    command,
                    "--json",
                    "--no-verify",
                    "--out-dir",
                    output.to_str().unwrap(),
                    input.to_str().unwrap(),
                ]
            };
            let out = symlink_command(&args).unwrap();
            assert!(out.status.success(), "{out:?}");
            let name = if index == 0 { "linked.sc" } else { "cube.sc" };
            assert!(if command == "convert" && index == 0 {
                single.is_file()
            } else {
                output.join(name).is_file()
            });
            if index == 1 {
                assert_eq!(json_of(&out)["converted"], 1);
                assert!(!output.join("duplicate.sc").exists());
                assert!(!output.join("cycle").exists());
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn symlink_inputs_refuse_dangling_links_and_link_loops() {
    let _integration_test = crate::parallel_test();
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let dangling = root.path().join("dangling.f3d");
    let cycle = root.path().join("cycle.f3d");
    let other = root.path().join("other.f3d");
    symlink("missing.f3d", &dangling).unwrap();
    symlink("other.f3d", &cycle).unwrap();
    symlink("cycle.f3d", &other).unwrap();
    for command in ["convert", "convert-all"] {
        for input in [&dangling, &cycle] {
            let output = root.path().join(format!("out-{command}"));
            let single = output.with_extension("sc");
            let args = if command == "convert" {
                vec![
                    command,
                    "--no-verify",
                    input.to_str().unwrap(),
                    single.to_str().unwrap(),
                ]
            } else {
                vec![
                    command,
                    "--no-verify",
                    "--out-dir",
                    output.to_str().unwrap(),
                    input.to_str().unwrap(),
                ]
            };
            let out = symlink_command(&args).unwrap();
            assert!(!out.status.success(), "{out:?}");
            let message = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                message.contains(input.file_name().unwrap().to_str().unwrap()),
                "{message}"
            );
            if input == &dangling {
                assert!(message.contains("missing target"), "{message}");
            }
            assert!(!message.contains("panicked"), "{message}");
            assert!(!output
                .join(input.file_name().unwrap())
                .with_extension("sc")
                .exists());
        }
    }
}

/// Permission-only synthetic failure: no CAD decoder should reach these bytes.
#[cfg(any(unix, windows))]
#[test]
fn readonly_output_folder_fails_before_converting() {
    let _integration_test = crate::parallel_test();
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("unread.f3d");
    std::fs::write(&input, b"synthetic unread input").unwrap();
    let folder = root.path().join("read-only output");
    std::fs::create_dir(&folder).unwrap();
    #[cfg(unix)]
    let original = std::fs::metadata(&folder).unwrap().permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut readonly = original.clone();
        readonly.set_mode(0o555);
        std::fs::set_permissions(&folder, readonly).unwrap();
    }
    #[cfg(windows)]
    output_folder_acl(&folder, true);
    // Restore before assertions so a failure cannot leave a read-only test folder.
    let mut outputs = Vec::new();
    for nested in [false, true] {
        let destination = if nested {
            folder.join("new")
        } else {
            folder.clone()
        };
        outputs.push(dutchman(&[
            "convert-all",
            "--json",
            "--out-dir",
            destination.to_str().unwrap(),
            input.to_str().unwrap(),
        ]));
        outputs.push(dutchman(&[
            "convert",
            "--json",
            input.to_str().unwrap(),
            destination.join("out.sc").to_str().unwrap(),
        ]));
    }
    #[cfg(unix)]
    std::fs::set_permissions(&folder, original).unwrap();
    #[cfg(windows)]
    output_folder_acl(&folder, false);
    for output in outputs {
        assert_eq!(output.status.code(), Some(1));
        let report = json_of(&output);
        assert_eq!(report["ok"], false);
        let message = report["error"]["message"].as_str().unwrap();
        assert!(message.contains("read-only output"), "{message}");
        assert!(
            message.contains("choose a writable output folder"),
            "{message}"
        );
        assert!(!String::from_utf8_lossy(&output.stderr).contains("dutchman.progress"));
    }
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

#[cfg(windows)]
fn output_folder_acl(folder: &std::path::Path, deny: bool) {
    // Deny creating files and subfolders to Everyone, independent of account name.
    // These are directory rights; the shell's read-only attribute does not deny writes.
    let result = Command::new("icacls")
        .arg(folder)
        .args(if deny {
            ["/deny", "*S-1-1-0:(WD,AD)"]
        } else {
            ["/remove:d", "*S-1-1-0"]
        })
        .test_output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
}

#[cfg(windows)]
#[test]
fn readonly_output_folder_attribute_still_allows_conversion() {
    let _integration_test = crate::parallel_test();
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("customized output");
    std::fs::create_dir(&folder).unwrap();
    let original = std::fs::metadata(&folder).unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&folder, readonly).unwrap();
    let input = fixture("generated_unit_cube.f3d");
    let single = folder.join("single.sc");
    let converted = dutchman(&["convert", "--no-verify", &input, single.to_str().unwrap()]);
    let batch = dutchman(&[
        "convert-all",
        "--no-verify",
        "--out-dir",
        folder.to_str().unwrap(),
        &input,
    ]);
    std::fs::set_permissions(&folder, original).unwrap();
    assert!(converted.status.success(), "{converted:?}");
    assert!(batch.status.success(), "{batch:?}");
    assert!(single.is_file());
    assert!(folder.join("generated_unit_cube.sc").is_file());
}

/// Exercise the real CLI and its signal handler using only the generated cube fixture.
#[cfg(all(unix, debug_assertions))]
#[test]
fn interrupted_convert_removes_temporary_design() {
    let _integration_test = crate::parallel_test();
    use std::time::{Duration, Instant};

    for signal in ["-INT", "-TERM"] {
        for replace in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let output = folder.path().join("cube.sc");
            if replace {
                std::fs::write(&output, b"previous design").unwrap();
            }
            let mut command = Command::new(env!("CARGO_BIN_EXE_dutchman"));
            command
                .env("DUTCHMAN_SOLIDCRAFT_SEARCH", "none")
                .env("DUTCHMAN_NO_TRASH", "1")
                .env("DUTCHMAN_TEST_SLOW_OUTPUT", &output)
                .arg("convert")
                .arg(fixture("generated_unit_cube.f3d"))
                .arg(&output);
            if replace {
                command.arg("--replace");
            }
            let mut child = command.test_spawn().unwrap();
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                let partial = std::fs::read_dir(folder.path()).unwrap().any(|entry| {
                    let path = entry.unwrap().path();
                    path != output
                        && std::fs::read(path).is_ok_and(|bytes| bytes == b"partial test design")
                });
                if partial {
                    break;
                }
                if child.try_wait().unwrap().is_some() || Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("conversion did not reach the temporary design write");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(Command::new("kill")
                .args([signal, &child.id().to_string()])
                .status()
                .unwrap()
                .success());
            // Bound the exit wait too: a broken cancellation handler must fail, not hang CI.
            let deadline = Instant::now() + Duration::from_secs(10);
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break status;
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("interrupted conversion did not exit");
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(status.code(), Some(130));
            if replace {
                assert_eq!(std::fs::read(&output).unwrap(), b"previous design");
            } else {
                assert!(!output.exists());
            }
            assert_eq!(
                std::fs::read_dir(folder.path()).unwrap().count(),
                usize::from(replace)
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn symlink_inputs_keep_the_requested_paths() {
    let _integration_test = crate::parallel_test();
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::copy(fixture("synthetic_cube.ipt"), real.join("cube.ipt")).unwrap();
    let file_link = dir.path().join("chosen.ipt");
    let folder_link = dir.path().join("chosen-folder");
    symlink("real/cube.ipt", &file_link).unwrap();
    symlink("real", &folder_link).unwrap();
    for command in ["convert", "convert-all"] {
        for input in [&file_link, &folder_link] {
            let output = dir.path().join(format!(
                "{command}-{}",
                input.file_name().unwrap().to_str().unwrap()
            ));
            let output = if command == "convert" && input == &file_link {
                output.with_extension("sc")
            } else {
                output
            };
            let mut args = vec!["--json", "--no-verify"];
            args.insert(0, command);
            if command == "convert-all" {
                args.push("--out-dir");
            }
            // convert takes input then output; convert-all takes --out-dir then input.
            if command == "convert" {
                args.extend([input.to_str().unwrap(), output.to_str().unwrap()]);
            } else {
                args.extend([output.to_str().unwrap(), input.to_str().unwrap()]);
            }
            let out = dutchman(&args);
            assert!(out.status.success(), "{:?}", out);
            let report = json_of(&out);
            let result = if command == "convert-all" || input == &folder_link {
                assert_eq!(report["converted"], 1);
                &report["results"][0]
            } else {
                &report
            };
            let expected = if input == &folder_link {
                input.join("cube.ipt")
            } else {
                input.clone()
            };
            assert_eq!(result["input"]["path"], expected.to_str().unwrap());
            assert!(std::path::Path::new(result["output"]["path"].as_str().unwrap()).is_file());
        }
    }
}

#[cfg(unix)]
#[test]
fn symlink_inputs_name_a_missing_target() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("chosen.ipt");
    std::os::unix::fs::symlink("missing.ipt", &link).unwrap();
    for command in ["convert", "convert-all"] {
        let output = dir.path().join(format!("{command}.sc"));
        let args = if command == "convert" {
            vec![
                command,
                "--json",
                link.to_str().unwrap(),
                output.to_str().unwrap(),
            ]
        } else {
            vec![
                command,
                "--json",
                "--out-dir",
                output.to_str().unwrap(),
                link.to_str().unwrap(),
            ]
        };
        let out = dutchman(&args);
        assert_eq!(out.status.code(), Some(1));
        let report = json_of(&out);
        let result = if command == "convert-all" {
            &report["results"][0]
        } else {
            &report
        };
        assert_eq!(result["input"]["path"], link.to_str().unwrap());
        let message = result["error"]["message"].as_str().unwrap();
        assert!(message.contains(link.to_str().unwrap()), "{message}");
        assert!(message.contains("missing target missing.ipt"), "{message}");
    }
}

#[test]
fn convert_refuses_the_input_as_explicit_output_without_writing() {
    let _integration_test = crate::parallel_test();
    for replace in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("cube.f3d");
        std::fs::copy(fixture("generated_unit_cube.f3d"), &input).unwrap();
        let original = std::fs::read(&input).unwrap();
        let mut args = vec!["convert", input.to_str().unwrap(), input.to_str().unwrap()];
        if replace {
            args.push("--replace");
        }
        let out = dutchman(&args);
        assert!(!out.status.success());
        let message = String::from_utf8_lossy(&out.stderr);
        assert!(message.contains("is the input file"), "{message}");
        assert!(message.contains("will not be overwritten"), "{message}");
        assert_eq!(std::fs::read(&input).unwrap(), original);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn convert_all_refuses_same_folder_and_extension_before_writing() {
    let _integration_test = crate::parallel_test();
    for replace in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("synthetic.FCStd");
        // A synthetic placeholder: refusal must happen before decoding or invoking FreeCAD.
        let original = b"synthetic source that must remain untouched";
        std::fs::write(&input, original).unwrap();
        let journal = dir.path().join("journal.jsonl");
        let mut args = vec![
            "convert-all",
            dir.path().to_str().unwrap(),
            "--out-dir",
            dir.path().to_str().unwrap(),
            "--to",
            "fcstd",
            "--journal",
            journal.to_str().unwrap(),
        ];
        if replace {
            args.push("--replace");
        }
        let out = dutchman(&args);
        assert!(!out.status.success());
        let message = String::from_utf8_lossy(&out.stderr);
        assert!(message.contains("is the input file"), "{message}");
        assert!(message.contains("will not be overwritten"), "{message}");
        assert_eq!(std::fs::read(&input).unwrap(), original);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[cfg(feature = "freecad")]
#[test]
fn convert_all_progress_counts_match_the_five_file_summary() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let inputs = dir.path().join("inputs");
    std::fs::create_dir(&inputs).unwrap();
    // All CAD inputs are existing, documented synthetic fixtures. The partial
    // source has a failed Fillet while retaining geometry that can be converted.
    for (source, name) in [
        ("generated_unit_cube.f3d", "first.f3d"),
        ("synthetic_cube.ipt", "second.ipt"),
        ("freecad_preexisting_error.FCStd", "partial.FCStd"),
        ("empty_export.step", "empty.step"),
    ] {
        std::fs::copy(fixture(source), inputs.join(name)).unwrap();
    }
    std::fs::write(
        inputs.join("unsupported.txt"),
        b"synthetic unsupported input",
    )
    .unwrap();
    // Exercise both serial and concurrent progress aggregation.
    for jobs in ["1", "2"] {
        let out_dir = dir.path().join(format!("out-{jobs}"));
        let out = dutchman(&[
            "convert-all",
            "--json",
            "--no-verify",
            "--jobs",
            jobs,
            "--out-dir",
            out_dir.to_str().unwrap(),
            inputs.to_str().unwrap(),
        ]);
        let report = json_of(&out);
        assert_eq!(out.status.code(), Some(1), "{report}");
        assert_eq!(report["converted"], 3, "{report}");
        assert_eq!(report["failed"], 1, "{report}");
        assert_eq!(report["skipped"], 1, "{report}");
        let results = report["results"].as_array().unwrap();
        assert!(results.iter().any(|r| r["source_errors"]["count"] == 1));
        let total = ["converted", "failed", "skipped"]
            .iter()
            .map(|key| report[key].as_u64().unwrap())
            .sum::<u64>();
        assert_eq!(total, 5);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let events: Vec<serde_json::Value> = stderr
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let counts: Vec<_> = events
            .iter()
            .filter_map(|e| {
                e["job"]["done"]
                    .as_u64()
                    .map(|done| (done, e["job"]["total"].as_u64().unwrap()))
            })
            .collect();
        assert!(!counts.is_empty(), "{stderr}");
        assert!(counts
            .iter()
            .all(|&(done, planned)| done <= planned && planned == total));
        assert!(counts.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        assert_eq!(counts.last(), Some(&(total, total)));
        let summary = dutchman::batch::text(&report, false);
        assert!(
            summary.contains("3 converted, 1 failed, 1 skipped"),
            "{summary}"
        );
        let log = std::fs::read_to_string(out_dir.join("dutchman.log")).unwrap();
        assert!(log.ends_with("3 converted, 1 failed, 1 skipped\n"), "{log}");
    }
}

/// All bytes are authored headers or prefixes of existing synthetic fixtures.
#[test]
fn empty_and_truncated_inputs_give_recovery_advice() {
    let _integration_test = crate::parallel_test();
    let headers: [(&str, Vec<u8>); 5] = [
        ("step", b"ISO-10303-21;\nHEADER;\n".to_vec()),
        ("f3d", b"PK\x03\x04".to_vec()),
        (
            "sldprt",
            std::fs::read(fixture("solidworks_cube.sldprt")).unwrap()[..32].to_vec(),
        ),
        (
            "ipt",
            std::fs::read(fixture("synthetic_cube.ipt")).unwrap()[..32].to_vec(),
        ),
        ("par", vec![0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]),
    ];
    for (extension, header) in headers {
        for bytes in [Vec::new(), header] {
            for command in ["convert", "convert-all"] {
                let dir = tempfile::tempdir().unwrap();
                let input = dir.path().join(format!("input.{extension}"));
                let output = dir.path().join("output.sc");
                std::fs::write(&input, &bytes).unwrap();
                let mut args = vec![command, "--no-verify", input.to_str().unwrap()];
                args.extend(if command == "convert" {
                    vec!["-o", output.to_str().unwrap()]
                } else {
                    vec!["--out-dir", output.to_str().unwrap()]
                });
                let result = dutchman(&args);
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                );
                assert_eq!(
                    result.status.code(),
                    Some(1),
                    "{command} {extension}: {text}"
                );
                let text = text.to_lowercase();
                let description = if bytes.is_empty() {
                    "empty"
                } else {
                    "incomplete"
                };
                assert!(text.contains(description), "{command} {extension}: {text}");
                if bytes.is_empty() {
                    assert!(text.contains("export") && text.contains("copy"), "{text}");
                } else {
                    assert!(
                        text.contains("export") || text.contains("save it again"),
                        "{text}"
                    );
                }
                assert!(
                    !text.contains("corrupt") && !text.contains("panicked"),
                    "{text}"
                );
                assert!(!output.is_file());
            }
        }
    }
}

#[test]
fn a_fusion_file_cut_short_exits_1_and_says_to_export_it_again() {
    let _integration_test = crate::parallel_test();
    let cube = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for cut in [10, 400, 640, 1400, 5000, cube.len() - 10] {
        let input = dir.path().join(format!("cut_{cut}.f3d"));
        let output = dir.path().join(format!("cut_{cut}.solidcraft"));
        std::fs::write(&input, &cube[..cut]).unwrap();
        let out = dutchman(&["convert", input.to_str().unwrap(), output.to_str().unwrap()]);
        let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
        assert_ne!(
            out.status.code(),
            Some(101),
            "cut at {cut} panicked: {stderr}"
        );
        if out.status.code() == Some(0) {
            // The whole parts converted; the report says the file ends early.
            continue;
        }
        assert_eq!(out.status.code(), Some(1), "cut at {cut}: {stderr}");
        assert!(stderr.contains("incomplete"), "cut at {cut}: {stderr}");
        assert!(stderr.contains("export"), "cut at {cut}: {stderr}");
        for word in ["invalid", "corrupt", "panic"] {
            assert!(!stderr.contains(word), "cut at {cut}: {word} in {stderr}");
        }
        assert!(!output.exists(), "cut at {cut} left an output");
    }
}

#[test]
fn every_subcommand_help_fits_100_columns_without_columns() {
    let _integration_test = crate::parallel_test();
    fn check(path: &[String]) {
        let mut children = Vec::new();
        for flag in ["-h", "--help"] {
            let output = Command::new(env!("CARGO_BIN_EXE_dutchman"))
                .args(path)
                .arg(flag)
                .env_remove("COLUMNS")
                .env("NO_COLOR", "1")
                .test_output()
                .unwrap();
            assert!(output.status.success(), "{path:?} {flag}: {output:?}");
            let help = String::from_utf8(output.stdout).unwrap();
            for line in help.lines() {
                assert!(
                    line.chars().count() <= 100,
                    "{path:?} {flag}: line exceeds 100 columns: {line}",
                );
            }
            if flag == "--help" {
                let mut in_commands = false;
                for line in help.lines() {
                    if line == "Commands:" {
                        in_commands = true;
                    } else if !line.is_empty() && !line.starts_with(' ') {
                        in_commands = false;
                    } else if in_commands && line.starts_with("  ") {
                        // Command rows start in column three; wrapped descriptions do not.
                        if let Some(name) = line.strip_prefix("  ") {
                            if !name.starts_with(' ') {
                                if let Some(name) = name.split_whitespace().next() {
                                    if name != "help" {
                                        children.push(name.to_owned());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if path.is_empty() {
            assert!(children.iter().any(|name| name == "convert"));
            assert!(children.iter().any(|name| name == "onshape"));
        }
        for child in children {
            let mut path = path.to_vec();
            path.push(child);
            check(&path);
        }
    }

    check(&[]);
}

#[test]
fn quiet_diagnose_keeps_results_and_hides_progress() {
    let _integration_test = crate::parallel_test();
    for flag in [None, Some("--quiet"), Some("-q")] {
        let dir = tempfile::tempdir().unwrap();
        let input = fixture("generated_unit_cube.f3d");
        let mut args = vec!["diagnose", &input, "--out", dir.path().to_str().unwrap()];
        if let Some(flag) = flag {
            args.push(flag);
        }
        let out = dutchman(&args);
        assert!(out.status.success(), "{out:?}");
        assert!(!out.stdout.is_empty());
        let report: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("diagnose/report.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["status"], "complete");
        let stderr = String::from_utf8_lossy(&out.stderr);
        if flag.is_some() {
            assert!(out.stderr.is_empty(), "{stderr}");
        } else {
            assert!(stderr.contains("reading the design"), "{stderr}");
        }
    }
}

#[test]
fn quiet_keeps_errors_on_stderr_and_preserves_exit_codes() {
    let _integration_test = crate::parallel_test();
    for command in ["convert", "convert-all", "diagnose"] {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.f3d");
        // Each run gets its own output, so a folder an earlier run made never changes the error.
        let args = |run: &str| {
            let mut args = vec![command.to_owned(), missing.to_str().unwrap().to_owned()];
            let out = dir.path().join(run);
            match command {
                "convert" => args.extend([
                    "--no-verify".to_owned(),
                    "--no-memory-check".to_owned(),
                    "-o".to_owned(),
                    out.with_extension("sc").to_str().unwrap().to_owned(),
                ]),
                "convert-all" => args.extend([
                    "--to".to_owned(),
                    "dxf".to_owned(),
                    "--out-dir".to_owned(),
                    out.to_str().unwrap().to_owned(),
                ]),
                _ => args.extend(["--out".to_owned(), out.to_str().unwrap().to_owned()]),
            }
            args
        };
        let run = |args: &[String]| dutchman(&args.iter().map(String::as_str).collect::<Vec<_>>());
        let baseline = run(&args("baseline"));
        assert!(!baseline.status.success(), "{command}: {baseline:?}");
        for flag in ["--quiet", "-q"] {
            let mut quiet_args = args(flag.trim_start_matches('-'));
            quiet_args.insert(0, flag.to_owned());
            let out = run(&quiet_args);
            assert_eq!(out.status.code(), baseline.status.code(), "{command}");
            // Quiet leaves out progress, plans and the invitation to help.
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(!stdout.contains("Want to help"), "{command}: {stdout}");
            assert!(!stdout.contains("s elapsed"), "{command}: {stdout}");
            let error = String::from_utf8_lossy(&out.stderr);
            assert!(error.contains("dutchman:"), "{command}: {error}");
            assert!(!error.contains("reading the design"), "{error}");
            assert!(!error.contains("s elapsed"), "{error}");
            assert_eq!(
                error.lines().last(),
                String::from_utf8_lossy(&baseline.stderr).lines().last(),
                "{command}"
            );
        }
    }
}

#[test]
fn quiet_short_flag_accepts_shorthand_conversion() {
    let _integration_test = crate::parallel_test();
    let dir = tempfile::tempdir().unwrap();
    let input = fixture("generated_unit_cube.f3d");
    let output = dir.path().join("quiet.sc");
    let out = dutchman(&[
        "-q",
        &input,
        output.to_str().unwrap(),
        "--no-verify",
        "--json",
    ]);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty());
    assert_eq!(json_of(&out)["ok"], true);
}

#[test]
fn convert_all_preserves_colliding_outputs_and_reports_the_rename() {
    let _integration_test = crate::parallel_test();
    use std::io::Write as _;

    let dir = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(fixture("generated_unit_cube.f3d")).unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    std::fs::write(first.join("A.f3d"), &bytes).unwrap();
    std::fs::write(second.join("A.f3d"), &bytes).unwrap();
    let archive = dir.path().join("project.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
    zip.start_file("A.f3d", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&bytes).unwrap();
    zip.finish().unwrap();
    // Loose files in a zip go into a folder named after the zip, so they collide with a folder
    // input that holds a subfolder of that name.
    let tree = dir.path().join("tree");
    std::fs::create_dir_all(tree.join("project")).unwrap();
    std::fs::write(tree.join("project").join("A.f3d"), &bytes).unwrap();
    // Separate source folders also work on case-insensitive source filesystems.
    let lower = dir.path().join("lower");
    std::fs::create_dir(&lower).unwrap();
    std::fs::write(lower.join("a.f3d"), &bytes).unwrap();
    for (case, inputs, folder, requested, expected) in [
        ("folders", vec![first.clone(), second], "", "A.sc", "A-2.sc"),
        ("zip", vec![tree, archive], "project", "A.sc", "A-2.sc"),
        (
            "case",
            vec![first.join("A.f3d"), lower.join("a.f3d")],
            "",
            "a.sc",
            "a-2.sc",
        ),
    ] {
        for replace in [false, true] {
            let out = dir.path().join(format!("{case}-{replace}"));
            let mut args = vec![
                "convert-all",
                "--json",
                "--no-verify",
                "--out-dir",
                out.to_str().unwrap(),
            ];
            if replace {
                args.push("--replace");
            }
            args.extend(inputs.iter().map(|path| path.to_str().unwrap()));
            let result = dutchman(&args);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let report = json_of(&result);
            assert_eq!(report["converted"], 2, "{report}");
            let results = report["results"].as_array().unwrap();
            let paths: std::collections::BTreeSet<_> = results
                .iter()
                .map(|r| {
                    let path = r["output"]["path"].as_str().unwrap();
                    assert!(std::path::Path::new(path).is_file());
                    dutchman_core::safe_output::portable_path_key(std::path::Path::new(path))
                })
                .collect();
            assert_eq!(paths.len(), 2);
            let saved = out.join(folder);
            let listing: Vec<_> = std::fs::read_dir(&saved)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert!(
                saved.join("A.sc").is_file(),
                "{case} replace={replace}: {listing:?} {report}"
            );
            assert!(
                saved.join(expected).is_file(),
                "{case} replace={replace}: expected {expected} in {listing:?} {report}"
            );
            let renamed = results
                .iter()
                .find(|r| r["output"]["note"].is_string())
                .unwrap();
            let requested = saved.join(requested);
            assert_eq!(
                renamed["output"]["requested_path"],
                requested.to_str().unwrap()
            );
            assert!(dutchman::batch::text(&report, false).contains("saved as"));
        }
    }
}
