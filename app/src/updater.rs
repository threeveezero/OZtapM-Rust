//! Opt-in updates from the official public GitHub Windows release.
//! Network work runs off the UI thread. A separate Windows helper installs
//! only after confirmation and process exit, with a per-file rollback backup.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const REPO: &str = "threeveezero/OZtapM-Rust";
const VERSION_FILE: &str = ".oztapm-version";

#[derive(Debug)]
pub struct Release {
    pub tag: String,
    url: String,
    size: u64,
    digest: String,
}

pub struct PreparedUpdate {
    folder: PathBuf,
    executable: PathBuf,
}

pub enum UpdateEvent {
    Checked(Result<Option<Release>, String>),
    Downloaded(Result<PreparedUpdate, String>),
}

pub struct Updater {
    receiver: Option<Receiver<UpdateEvent>>,
    pub status: String,
}

impl Default for Updater {
    fn default() -> Self {
        Self {
            receiver: None,
            status: "CHECK FOR UPDATES".into(),
        }
    }
}

impl Updater {
    pub fn busy(&self) -> bool {
        self.receiver.is_some()
    }

    pub fn check(&mut self) {
        if self.busy() {
            return;
        }
        self.status = "CHECKING GITHUB...".into();
        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        std::thread::spawn(move || {
            let result = check_release();
            let _ = sender.send(UpdateEvent::Checked(result));
        });
    }

    pub fn download(&mut self, release: Release) {
        if self.busy() {
            return;
        }
        self.status = "DOWNLOADING UPDATE...".into();
        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        std::thread::spawn(move || {
            let result = prepare_update(&release);
            let _ = sender.send(UpdateEvent::Downloaded(result));
        });
    }

    pub fn poll(&mut self) -> Option<UpdateEvent> {
        match self.receiver.as_ref()?.try_recv() {
            Ok(event) => {
                self.receiver = None;
                Some(event)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.receiver = None;
                Some(UpdateEvent::Checked(Err(
                    "The update worker stopped. Please try again.".into(),
                )))
            }
        }
    }
}

fn version(value: &str) -> Option<[u64; 3]> {
    let value = value.trim().strip_prefix('v').unwrap_or(value.trim());
    let parts: Vec<_> = value.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some([
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ])
}

pub fn installed_version() -> String {
    static INSTALLED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    INSTALLED
        .get_or_init(|| {
            std::env::current_exe()
                .ok()
                .and_then(|path| fs::read_to_string(path.parent()?.join(VERSION_FILE)).ok())
                .filter(|text| version(text).is_some())
                .map(|text| text.trim().to_owned())
                .unwrap_or_else(|| format!("v{}", env!("CARGO_PKG_VERSION")))
        })
        .clone()
}

fn powershell() -> Result<Command, String> {
    if !cfg!(windows) {
        return Err("Automatic installation is only supported on Windows.".into());
    }
    // Use the Windows-supplied executable, not a program from the game folder.
    let system = std::env::var_os("SystemRoot").ok_or("Windows system directory is unavailable")?;
    let mut command =
        Command::new(PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
    ]);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    Ok(command)
}

fn run_script(script: &str, variables: &[(&str, String)]) -> Result<String, String> {
    let mut command = powershell()?;
    command.args(["-Command", script]);
    for (key, value) in variables {
        command.env(key, value);
    }
    let output = command
        .output()
        .map_err(|e| format!("Cannot start Windows update helper: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "GitHub update failed. {}",
            error.trim().chars().take(1200).collect::<String>()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_start_matches('\u{feff}')
        .trim()
        .to_owned())
}

fn check_release() -> Result<Option<Release>, String> {
    let output = run_script(CHECK_PS, &[])?;
    let release = parse_release(&output)?;
    let current =
        version(&installed_version()).ok_or("The installed release version is invalid")?;
    if version(&release.tag).ok_or("Unsupported release version")? <= current {
        return Ok(None);
    }
    Ok(Some(release))
}

fn parse_release(output: &str) -> Result<Release, String> {
    let lines: Vec<_> = output.lines().map(str::trim).collect();
    if lines.len() != 4 {
        return Err("GitHub returned an invalid release response.".into());
    }
    let tag = lines[0];
    if !tag.starts_with('v') || version(tag).is_none() {
        return Err("Release tags must use vMAJOR.MINOR.PATCH.".into());
    }
    let prefix = format!("https://github.com/{REPO}/releases/download/{tag}/OZtapM-win64_");
    if !lines[1].starts_with(&prefix) || !lines[1].ends_with(".zip") {
        return Err("The release does not contain an official Windows x64 ZIP.".into());
    }
    let size = lines[2]
        .parse::<u64>()
        .map_err(|_| "Invalid release size")?;
    if size == 0 || size > 2_147_483_648 {
        return Err("The release ZIP exceeds the supported size.".into());
    }
    let digest = lines[3];
    if digest != "none"
        && !(digest.len() == 71
            && digest.starts_with("sha256:")
            && digest[7..].bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("Invalid GitHub asset digest.".into());
    }
    Ok(Release {
        tag: tag.to_owned(),
        url: lines[1].to_owned(),
        size,
        digest: digest.to_owned(),
    })
}

fn install_directory(executable: &Path) -> Result<PathBuf, String> {
    let root = executable
        .parent()
        .ok_or("Cannot locate the game installation")?;
    if !executable
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("oztapm.exe"))
        || !root.join("assets").is_dir()
        || !root.join("skins").is_dir()
        || root.join("Cargo.toml").exists()
    {
        return Err("Run the packaged Windows game beside its assets and skins folders. Updating a source/build directory is disabled.".into());
    }
    Ok(root.to_path_buf())
}

fn prepare_update(release: &Release) -> Result<PreparedUpdate, String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = install_directory(&executable)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let folder = root.join(format!(".oztapm-update-{}-{stamp}", std::process::id()));
    fs::create_dir(&folder)
        .map_err(|e| format!("Cannot write beside the game. Move it to a writable folder: {e}"))?;
    fs::write(folder.join("install.ps1"), INSTALL_PS).map_err(|e| e.to_string())?;
    let result = run_script(
        PREPARE_PS,
        &[
            ("OZTAP_UPDATE_FOLDER", folder.display().to_string()),
            ("OZTAP_UPDATE_URL", release.url.clone()),
            ("OZTAP_UPDATE_SIZE", release.size.to_string()),
            ("OZTAP_UPDATE_DIGEST", release.digest.clone()),
            ("OZTAP_UPDATE_TAG", release.tag.clone()),
        ],
    );
    if let Err(error) = result {
        // Only this invocation's newly-created staging folder is removed.
        let _ = fs::remove_dir_all(&folder);
        return Err(error);
    }
    Ok(PreparedUpdate { folder, executable })
}

impl PreparedUpdate {
    pub fn launch(&self) -> Result<(), String> {
        let mut command = powershell()?;
        command.arg("-File").arg(self.folder.join("install.ps1"));
        command
            .env("OZTAP_UPDATE_FOLDER", &self.folder)
            .env("OZTAP_UPDATE_EXE", &self.executable)
            .env("OZTAP_UPDATE_PID", std::process::id().to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
            .spawn()
            .map_err(|e| format!("Cannot start the installer: {e}"))?;
        Ok(())
    }

    pub fn discard(&self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

const CHECK_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
try {
    $release = Invoke-RestMethod -Uri 'https://api.github.com/repos/threeveezero/OZtapM-Rust/releases/latest' -Headers @{ 'User-Agent'='OZtapM-Updater'; Accept='application/vnd.github+json' } -TimeoutSec 30
    if ($release.draft -or $release.prerelease -or $release.tag_name -cnotmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'No supported stable release was found.' }
    $assets = @($release.assets | Where-Object { $_.name -cmatch '\AOZtapM-win64_[A-Za-z0-9_.-]+\.zip\z' })
    if ($assets.Count -ne 1) { throw 'Publish exactly one OZtapM-win64_*.zip Windows asset in the release.' }
    $asset = $assets[0]
    $expected = 'https://github.com/threeveezero/OZtapM-Rust/releases/download/' + $release.tag_name + '/' + $asset.name
    if ($asset.browser_download_url -cne $expected) { throw 'Unexpected release download address.' }
    $digest = 'none'
    if ($asset.digest) { $digest = [string]$asset.digest }
    [Console]::WriteLine([string]$release.tag_name)
    [Console]::WriteLine([string]$asset.browser_download_url)
    [Console]::WriteLine([string]$asset.size)
    [Console]::WriteLine($digest)
} catch {
    [Console]::Error.WriteLine('Cannot check the public GitHub release. Check your connection and ensure the repository and release are public. ' + $_.Exception.Message)
    exit 1
}
"#;

const PREPARE_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
try {
    $folder = $env:OZTAP_UPDATE_FOLDER
    $archive = Join-Path $folder 'release.zip'
    Invoke-WebRequest -UseBasicParsing -Uri $env:OZTAP_UPDATE_URL -OutFile $archive -TimeoutSec 1800 -Headers @{ 'User-Agent'='OZtapM-Updater' }
    if ((Get-Item -LiteralPath $archive).Length -ne [long]$env:OZTAP_UPDATE_SIZE) { throw 'The download is incomplete.' }
    if ($env:OZTAP_UPDATE_DIGEST -ne 'none') {
        $actual = 'sha256:' + (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -cne $env:OZTAP_UPDATE_DIGEST.ToLowerInvariant()) { throw 'The ZIP failed GitHub digest verification.' }
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $payload = Join-Path $folder 'payload'
    [IO.Directory]::CreateDirectory($payload) | Out-Null
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $seen = New-Object 'Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
        [long]$total = 0
        if ($zip.Entries.Count -gt 100000) { throw 'Too many ZIP entries.' }
        foreach ($entry in $zip.Entries) {
            $name = $entry.FullName.Replace('\','/')
            if ($name -notlike 'OZtapM/*') { throw 'The ZIP must contain one OZtapM folder.' }
            $relative = $name.Substring(7).TrimEnd('/')
            if (-not $relative) { continue }
            foreach ($part in $relative.Split('/')) {
                if (-not $part -or $part -eq '.' -or $part -eq '..' -or $part -match '[<>:"|?*\x00-\x1f]' -or $part -match '[. ]$' -or $part -match '^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])(\.|$)') { throw 'Unsafe path in release ZIP.' }
            }
            if ((($entry.ExternalAttributes -shr 16) -band 0xF000) -eq 0xA000) { throw 'Links are not permitted in release ZIPs.' }
            $directory = $name.EndsWith('/')
            if ($directory) {
                if ($relative -notmatch '^(assets|skins)(/|$)') { throw 'Unexpected directory in release ZIP.' }
                continue
            }
            if ($relative -notmatch '^(oztapm\.exe|README\.txt|\.oztapm-version|assets/.+|skins/.+)$') { throw 'Unexpected file in release ZIP.' }
            if (-not $seen.Add($relative)) { throw 'Duplicate ZIP destination.' }
            $total += $entry.Length
            if ($total -gt 8589934592 -or $entry.Length -gt 2147483648) { throw 'Unpacked release exceeds the size limit.' }
            $destination = Join-Path $payload $relative
            [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($destination)) | Out-Null
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $destination, $false)
        }
    } finally { $zip.Dispose() }
    $exe = Join-Path $payload 'oztapm.exe'
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf) -or -not (Test-Path -LiteralPath (Join-Path $payload 'assets') -PathType Container) -or -not (Test-Path -LiteralPath (Join-Path $payload 'skins') -PathType Container)) { throw 'Release executable, assets or skins are missing.' }
    $stream = [IO.File]::OpenRead($exe)
    try { if ($stream.ReadByte() -ne 77 -or $stream.ReadByte() -ne 90) { throw 'Invalid Windows executable.' } } finally { $stream.Dispose() }
    [IO.File]::WriteAllText((Join-Path $payload '.oztapm-version'), $env:OZTAP_UPDATE_TAG)
    Remove-Item -LiteralPath $archive
    [Console]::WriteLine('ready')
} catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }
"#;

const INSTALL_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$folder = [IO.Path]::GetFullPath($env:OZTAP_UPDATE_FOLDER)
$exe = [IO.Path]::GetFullPath($env:OZTAP_UPDATE_EXE)
$root = Split-Path -LiteralPath $exe
$payload = Join-Path $folder 'payload'
$backup = Join-Path $folder 'backup'
$log = Join-Path $folder 'install.log'
$changed = New-Object 'Collections.Generic.List[object]'
$committed = $false
try {
    # Never force-terminate the game or copy over a still-running executable.
    $game = Get-Process -Id ([int]$env:OZTAP_UPDATE_PID) -ErrorAction SilentlyContinue
    if ($game -and -not $game.WaitForExit(120000)) { throw 'The game did not close. Installation was cancelled.' }
    $files = @(Get-ChildItem -LiteralPath $payload -Recurse -File)
    if (-not $files.Count) { throw 'The prepared update is missing.' }
    # Back up and validate every destination before changing the first file.
    $plan = New-Object 'Collections.Generic.List[object]'
    foreach ($file in $files) {
        $relative = $file.FullName.Substring($payload.Length + 1)
        $target = Join-Path $root $relative
        $probe = $target
        while ($probe -and $probe -ne (Split-Path -LiteralPath $root)) {
            if (Test-Path -LiteralPath $probe) {
                if ((Get-Item -LiteralPath $probe -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Update destinations may not contain links or junctions.' }
            }
            if ($probe -eq $root) { break }
            $probe = Split-Path -LiteralPath $probe
        }
        $old = Join-Path $backup $relative
        $exists = Test-Path -LiteralPath $target
        if ($exists) {
            [IO.Directory]::CreateDirectory((Split-Path -LiteralPath $old)) | Out-Null
            [IO.File]::Copy($target, $old, $false)
        }
        $plan.Add([pscustomobject]@{ Source=$file.FullName; Target=$target; Old=$old; Existed=$exists })
    }
    foreach ($item in $plan) {
        [IO.Directory]::CreateDirectory((Split-Path -LiteralPath $item.Target)) | Out-Null
        $changed.Add($item)
        [IO.File]::Copy($item.Source, $item.Target, $true)
    }
    $committed = $true
    [IO.File]::WriteAllText($log, 'Update installed successfully. Previous files are in backup. User data was not changed.')
    Start-Process -FilePath $exe -WorkingDirectory $root
} catch {
    $message = $_.Exception.Message
    if (-not $committed) {
        for ($i = $changed.Count - 1; $i -ge 0; $i--) {
            $item = $changed[$i]
            try {
                if ($item.Existed) { [IO.File]::Copy($item.Old, $item.Target, $true) }
                elseif (Test-Path -LiteralPath $item.Target) { Remove-Item -LiteralPath $item.Target -Force }
            } catch { $message += "`r`nRollback problem: " + $_.Exception.Message }
        }
        $message = 'Installation failed. Previous files were restored where possible. ' + $message
    } else { $message = 'Update installed, but automatic restart failed. Start oztapm.exe manually. ' + $message }
    try { [IO.File]::WriteAllText($log, $message) } catch {}
    try {
        Add-Type -AssemblyName System.Windows.Forms
        [Windows.Forms.MessageBox]::Show($message + "`r`nBackup and log: " + $folder, 'OZtapM update') | Out-Null
    } catch {}
    exit 1
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_numeric_and_reject_shell_input() {
        assert!(version("v0.10.0") > version("v0.9.99"));
        assert_eq!(version("1.2.3"), Some([1, 2, 3]));
        for bad in [
            "v1.2",
            "v1.2.3-beta",
            "v1.2.3;whoami",
            "v1.2.-3",
            "v1.2.3.4",
        ] {
            assert!(version(bad).is_none());
        }
    }

    #[test]
    fn accepts_only_official_windows_release_metadata() {
        let valid = "v0.1.1\nhttps://github.com/threeveezero/OZtapM-Rust/releases/download/v0.1.1/OZtapM-win64_test.zip\n1234\nnone";
        assert_eq!(parse_release(valid).unwrap().tag, "v0.1.1");
        assert!(parse_release(&valid.replace("github.com", "example.com")).is_err());
        assert!(parse_release(&valid.replace("1234", "0")).is_err());
        assert!(parse_release(&valid.replace("none", "invalid")).is_err());
    }

    #[test]
    fn source_and_unpackaged_directories_cannot_be_updated() {
        assert!(install_directory(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../oztapm.exe")
                .as_path()
        )
        .is_err());
        assert!(install_directory(Path::new("oztapm.exe")).is_err());
    }

    // Local fixtures only: no GitHub requests, live game replacement or launch.
    #[cfg(windows)]
    #[test]
    fn windows_helpers_validate_downloads_install_and_rollback() {
        use std::io::Write;
        use zip::write::SimpleFileOptions;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/updater-test");
        fs::create_dir_all(&root).unwrap();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = root.join(format!("{}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let archive = root.join("fixture.zip");
        let make_archive = |bad: bool| {
            let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            for (name, data) in [
                ("OZtapM/oztapm.exe", "MZnew-game"),
                ("OZtapM/assets/test.txt", "new-art"),
                ("OZtapM/skins/test.txt", "new-skin"),
            ] {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(data.as_bytes()).unwrap();
            }
            if bad {
                zip.start_file("OZtapM/../escaped.txt", SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b"must not escape").unwrap();
            }
            zip.finish().unwrap();
        };
        let mock_download = "function Invoke-WebRequest { param([switch]$UseBasicParsing, $Uri, $OutFile, $TimeoutSec, $Headers) [IO.File]::Copy($env:TEST_ARCHIVE, $OutFile) }\n";
        let prepare = |folder: &Path| {
            fs::create_dir_all(folder).unwrap();
            run_script(
                &format!("{mock_download}{PREPARE_PS}"),
                &[
                    ("TEST_ARCHIVE", archive.display().to_string()),
                    ("OZTAP_UPDATE_FOLDER", folder.display().to_string()),
                    (
                        "OZTAP_UPDATE_SIZE",
                        fs::metadata(&archive).unwrap().len().to_string(),
                    ),
                    ("OZTAP_UPDATE_DIGEST", "none".into()),
                    ("OZTAP_UPDATE_TAG", "v0.1.1".into()),
                ],
            )
        };
        make_archive(true);
        assert!(prepare(&root.join("bad")).is_err());
        assert!(!root.join("bad/escaped.txt").exists());
        make_archive(false);
        let stage = root.join("good");
        assert_eq!(prepare(&stage).unwrap(), "ready");
        assert_eq!(
            fs::read_to_string(stage.join("payload/.oztapm-version")).unwrap(),
            "v0.1.1"
        );

        let install = root.join("game");
        fs::create_dir_all(install.join("OZtap DATA/Profiles")).unwrap();
        fs::write(install.join("oztapm.exe"), b"MZold-game").unwrap();
        fs::write(
            install.join("OZtap DATA/Profiles/sentinel"),
            b"private-data",
        )
        .unwrap();
        let mock_install = "function Get-Process { param($Id, $ErrorAction) return $null }\nfunction Start-Process { param($FilePath, $WorkingDirectory) [IO.File]::WriteAllText((Join-Path $WorkingDirectory 'restart-test'), $FilePath) }\n";
        // Remove interactive failure UI only in this isolated test copy.
        let script = INSTALL_PS.replace("[Windows.Forms.MessageBox]::Show($message + \"`r`nBackup and log: \" + $folder, 'OZtapM update') | Out-Null", "[Console]::WriteLine($message)");
        let variables = [
            ("OZTAP_UPDATE_FOLDER", stage.display().to_string()),
            (
                "OZTAP_UPDATE_EXE",
                install.join("oztapm.exe").display().to_string(),
            ),
            ("OZTAP_UPDATE_PID", "0".into()),
        ];
        // Fail after copying the executable to exercise restoration of changed
        // files and removal of files newly added earlier in the transaction.
        let failing = script.replace("[IO.File]::Copy($item.Source, $item.Target, $true)", "[IO.File]::Copy($item.Source, $item.Target, $true); if ($item.Target.EndsWith('oztapm.exe')) { throw 'Injected copy failure' }");
        assert!(run_script(&format!("{mock_install}{failing}"), &variables).is_err());
        assert_eq!(fs::read(install.join("oztapm.exe")).unwrap(), b"MZold-game");
        assert!(!install.join(".oztapm-version").exists());
        assert!(!install.join("restart-test").exists());
        // A retry uses another fresh staging folder, like the real UI.
        let retry = root.join("retry");
        prepare(&retry).unwrap();
        let mut variables = variables;
        variables[0].1 = retry.display().to_string();
        run_script(&format!("{mock_install}{script}"), &variables).unwrap();
        assert_eq!(fs::read(install.join("oztapm.exe")).unwrap(), b"MZnew-game");
        assert_eq!(
            fs::read(retry.join("backup/oztapm.exe")).unwrap(),
            b"MZold-game"
        );
        assert_eq!(
            fs::read(install.join("OZtap DATA/Profiles/sentinel")).unwrap(),
            b"private-data"
        );
        assert!(install.join("restart-test").is_file());
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn github_check_selects_only_one_stable_windows_asset() {
        let mock = r#"
function Invoke-RestMethod {
    param($Uri, $Headers, $TimeoutSec)
    [pscustomobject]@{
        draft=$false; prerelease=$false; tag_name='v0.2.0'
        assets=@([pscustomobject]@{
            name='OZtapM-win64_fixture.zip'; size=456; digest=$null
            browser_download_url='https://github.com/threeveezero/OZtapM-Rust/releases/download/v0.2.0/OZtapM-win64_fixture.zip'
        })
    }
}
"#;
        let output = run_script(&format!("{mock}{CHECK_PS}"), &[]).unwrap();
        assert_eq!(parse_release(&output).unwrap().tag, "v0.2.0");
        let prerelease = mock.replace("prerelease=$false", "prerelease=$true");
        assert!(run_script(&format!("{prerelease}{CHECK_PS}"), &[]).is_err());
        let wrong_asset = mock.replace("OZtapM-win64_", "source-");
        assert!(run_script(&format!("{wrong_asset}{CHECK_PS}"), &[]).is_err());
    }
}
