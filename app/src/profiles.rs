//! Local accounts and their play records, stored under `OZtap DATA/Profiles`.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use oztapm_engine::hit_result::{HitResult, DISPLAY_ORDER};

use crate::vault::Vault;
use sha2::{Digest, Sha256};

pub const MAX_PROFILES: usize = 6;
pub const MAX_NAME: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub map: String,
    pub time: u64,
    pub score: i64,
    pub accuracy: f64,
    pub combo: i32,
    pub rank: String,
    pub health: f64,
    pub rate: f64,
    pub failed: bool,
    pub mods: String,
    pub label: String,
    pub creator: String,
    pub counts: Vec<(HitResult, i32)>,
    /// Number of pauses and total seconds paused; `None` for older plays.
    pub pauses: Option<(u32, f64)>,
    /// Random play ID, independent of score/second; absent for legacy records.
    pub replay_id: Option<String>,
}

fn clean(text: &str) -> String {
    text.replace(['\t', '\n', '\r'], " ")
}

impl Record {
    fn to_line(&self) -> String {
        let counts = self
            .counts
            .iter()
            .map(|(result, count)| format!("{result:?}:{count}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut line = format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{counts}",
            self.map,
            self.time,
            self.score,
            self.accuracy,
            self.combo,
            self.rank,
            self.health,
            self.rate,
            self.failed,
            clean(&self.mods),
            clean(&self.label),
            clean(&self.creator),
        );
        if self.replay_id.is_some() {
            let (count, seconds) = self.pauses.map_or((String::new(), String::new()),
                |(count, seconds)| (count.to_string(), seconds.to_string()));
            line.push_str(&format!("\t{count}\t{seconds}\t{}", self.replay_id.as_deref().unwrap()));
        } else if let Some((count, seconds)) = self.pauses {
            line.push_str(&format!("\t{count}\t{seconds}"));
        }
        line
    }

    fn from_line(line: &str) -> Option<Self> {
        let fields: Vec<&str> = line.split('\t').collect();
        if !matches!(fields.len(), 13 | 15 | 16) {
            return None;
        }
        let counts = fields[12]
            .split(',')
            .filter_map(|entry| {
                let (name, count) = entry.split_once(':')?;
                let result = DISPLAY_ORDER
                    .iter()
                    .copied()
                    .find(|result| format!("{result:?}") == name)?;
                Some((result, count.parse().ok()?))
            })
            .collect();
        Some(Self {
            map: fields[0].to_owned(),
            time: fields[1].parse().ok()?,
            score: fields[2].parse().ok()?,
            accuracy: fields[3].parse().ok()?,
            combo: fields[4].parse().ok()?,
            rank: fields[5].to_owned(),
            health: fields[6].parse().ok()?,
            rate: fields[7].parse().ok()?,
            failed: fields[8].parse().ok()?,
            mods: fields[9].to_owned(),
            label: fields[10].to_owned(),
            creator: fields[11].to_owned(),
            counts,
            pauses: match (fields.get(13), fields.get(14)) {
                (Some(count), Some(seconds)) if !count.is_empty() && !seconds.is_empty() => Some((count.parse().ok()?, seconds.parse().ok()?)),
                _ => None,
            },
            replay_id: match fields.get(15) {
                Some(id) if valid_play_id(id) => Some((*id).to_owned()),
                Some(_) => return None,
                None => None,
            },
        })
    }
}

/// Full chart content, not a path or website ID (which can be missing/reused).
/// Normalize BOM/line endings only. Revisions with different notes stay separate.
pub fn chart_key_text(text: &str) -> String {
    let mut hash = Sha256::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        hash.update(line.as_bytes());
        hash.update(b"\n");
    }
    format!("sha256-{:x}", hash.finalize())
}

pub fn map_key(osu_path: &Path) -> Option<String> {
    Some(chart_key_text(&crate::content_safety::read_text(osu_path).ok()?))
}

/// Keep old scores/replays visible without rewriting their IDs or sealed data.
pub fn legacy_map_key(osu_path: &Path, expected_chart_id: &str) -> Option<String> {
    let mut bytes = Vec::new();
    crate::content_safety::open_file(osu_path, crate::content_safety::MAX_TEXT).ok()?
        .take(crate::content_safety::MAX_TEXT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > crate::content_safety::MAX_TEXT { return None; }
    // osu! may replace a chart during a scan. Never attach another revision's
    // legacy records to the metadata/content ID we already read.
    if chart_key_text(std::str::from_utf8(&bytes).ok()?) != expected_chart_id { return None; }
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    Some(format!("{hash:016x}"))
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// `YYYY-MM-DD` (UTC) for a Unix time.
pub fn date_label(time: u64) -> String {
    let days = (time / 86_400) as i64 + 719_468;
    let era = days / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// One key press or release, in chart milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    pub time: f64,
    pub column: i32,
    pub pressed: bool,
}

fn valid_play_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn new_replay_id() -> Option<String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).ok()?;
    Some(random.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn replay_name(record: &Record) -> Option<String> {
    if let Some(id) = &record.replay_id {
        if !valid_play_id(id) || !record.map.starts_with("sha256-")
            || record.map.len() != 71 || !record.map[7..].bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        Some(format!("{}/{id}.rep", record.map))
    } else {
        Some(format!("{}-{}.rep", record.time, record.score))
    }
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub avatar: Option<PathBuf>,
    pub records: Vec<Record>,
}

pub struct Profiles {
    root: Option<PathBuf>,
    vault: Option<Vault>,
    pub list: Vec<Profile>,
    pub active: usize,
}

impl Profiles {
    /// Load every account, creating a first one if there is none.
    pub fn load(root: Option<PathBuf>, active_id: &str) -> Self {
        let mut list = Vec::new();
        let vault = root
            .as_ref()
            .and_then(|root| Vault::open(&root.join("secret.bin")));
        if let Some(entries) = root.as_ref().and_then(|root| fs::read_dir(root).ok()) {
            for directory in entries.flatten().map(|entry| entry.path()) {
                let Ok(name) = fs::read_to_string(directory.join("name.txt")) else {
                    continue;
                };
                let Some(id) = directory.file_name().and_then(|id| id.to_str()) else {
                    continue;
                };
                let records = vault
                    .as_ref()
                    .map(|vault| read_records(vault, &directory, id))
                    .unwrap_or_default();
                let avatar = directory.join("pfp.png");
                list.push(Profile {
                    id: id.to_owned(),
                    name: name.trim().to_owned(),
                    avatar: avatar.is_file().then_some(avatar),
                    records,
                });
            }
        }
        list.sort_by(|left, right| left.id.cmp(&right.id));
        list.truncate(MAX_PROFILES);
        let active = list.iter().position(|p| p.id == active_id).unwrap_or(0);
        let mut profiles = Self {
            root,
            vault,
            list,
            active,
        };
        if profiles.list.is_empty() {
            profiles.add("Player");
        }
        profiles
    }

    pub fn current(&self) -> &Profile {
        &self.list[self.active]
    }

    pub fn can_save(&self) -> bool { self.root.is_some() && self.vault.is_some() }

    fn folder(&self, index: usize) -> Option<PathBuf> {
        let folder = self.root.as_ref()?.join(&self.list[index].id);
        fs::create_dir_all(&folder).ok()?;
        Some(folder)
    }

    fn save_name(&self, index: usize) {
        if let Some(folder) = self.folder(index) {
            if let Err(error) = fs::write(folder.join("name.txt"), &self.list[index].name) {
                eprintln!("failed to save profile: {error}");
            }
        }
    }

    pub fn add(&mut self, name: &str) {
        if self.list.len() >= MAX_PROFILES {
            return;
        }
        let mut number = 1;
        while self.list.iter().any(|p| p.id == format!("profile-{number:02}")) {
            number += 1;
        }
        self.list.push(Profile {
            id: format!("profile-{number:02}"),
            name: name.chars().take(MAX_NAME).collect(),
            avatar: None,
            records: Vec::new(),
        });
        self.active = self.list.len() - 1;
        self.save_name(self.active);
    }

    pub fn rename(&mut self, name: &str) {
        self.list[self.active].name = name.chars().take(MAX_NAME).collect();
        self.save_name(self.active);
    }

    pub fn set_avatar(&mut self, source: &Path) {
        let Some(folder) = self.folder(self.active) else {
            return;
        };
        let target = folder.join("pfp.png");
        let saved = image::open(source).and_then(|image| {
            image
                .resize_to_fill(128, 128, image::imageops::FilterType::Triangle)
                .save(&target)
        });
        match saved {
            Ok(()) => self.list[self.active].avatar = Some(target),
            Err(error) => eprintln!("cannot use that picture: {error}"),
        }
    }

    pub fn add_record(&mut self, record: Record) {
        self.list[self.active].records.push(record);
        let (Some(folder), Some(vault)) = (self.folder(self.active), &self.vault) else {
            eprintln!("this play could not be saved: records are locked");
            return;
        };
        let profile = &self.list[self.active];
        if let Err(error) = write_records(vault, &folder, &profile.id, &profile.records) {
            eprintln!("failed to save the play record: {error}");
        }
    }

    /// Save the key presses of one of the current account's plays, sealed like
    /// the records.
    pub fn save_replay(&self, record: &Record, inputs: &[Input]) {
        let (Some(folder), Some(vault)) = (self.folder(self.active), &self.vault) else {
            return;
        };
        let Some(name) = replay_name(record) else { return; };
        let text: String = inputs
            .iter()
            .map(|input| {
                format!("{}\t{}\t{}\n", input.time, input.column, u8::from(input.pressed))
            })
            .collect();
        let owner = format!("{}/{name}", self.list[self.active].id);
        let Some(sealed) = vault.seal(&owner, &text) else {
            return;
        };
        let replays = folder.join("replays");
        let path = replays.join(&name);
        // Never overwrite another play. Legacy recordings keep their old path.
        let written = fs::create_dir_all(path.parent().unwrap()).and_then(|()| {
            let mut file = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
            file.write_all(&sealed)?;
            file.sync_all()
        });
        if let Err(error) = written {
            eprintln!("failed to save the replay: {error}");
        }
    }

    pub fn load_replay(&self, owner: usize, record: &Record) -> Option<Vec<Input>> {
        let id = &self.list.get(owner)?.id;
        let name = replay_name(record)?;
        let path = self.root.as_ref()?.join(id).join("replays").join(&name);
        let text = self
            .vault
            .as_ref()?
            .unseal(&format!("{id}/{name}"), &fs::read(path).ok()?)?;
        text.lines()
            .map(|line| {
                let mut fields = line.split('\t');
                Some(Input {
                    time: fields.next()?.parse().ok()?,
                    column: fields.next()?.parse().ok()?,
                    pressed: fields.next()? == "1",
                })
            })
            .collect()
    }

    /// Every account's plays of one chart, newest first, with the owner index.
    pub fn records_for(&self, map: &str) -> Vec<(usize, Record)> {
        self.records_for_chart(map, None)
    }

    pub fn records_for_chart(&self, map: &str, legacy: Option<&str>) -> Vec<(usize, Record)> {
        let mut found: Vec<(usize, Record)> = self
            .list
            .iter()
            .enumerate()
            .flat_map(|(owner, profile)| {
                profile
                    .records
                    .iter()
                    .filter(|record| record.map == map || legacy == Some(record.map.as_str()))
                    .map(move |record| (owner, record.clone()))
            })
            .collect();
        found.sort_by(|left, right| right.1.time.cmp(&left.1.time));
        found
    }
}

const SEALED: &str = "records.dat";
const PLAIN: &str = "records.txt";

fn parse_records(text: &str) -> Vec<Record> {
    text.lines().filter_map(Record::from_line).collect()
}

fn write_records(
    vault: &Vault,
    folder: &Path,
    id: &str,
    records: &[Record],
) -> std::io::Result<()> {
    let text: String = records.iter().map(|record| record.to_line() + "\n").collect();
    let sealed = vault
        .seal(id, &text)
        .ok_or_else(|| std::io::Error::other("encryption failed"))?;
    // Replace in one step so a crash cannot leave half a file.
    let temporary = folder.join("records.tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(&sealed)?;
    file.sync_all()?;
    fs::rename(temporary, folder.join(SEALED))
}

fn read_records(vault: &Vault, folder: &Path, id: &str) -> Vec<Record> {
    let path = folder.join(SEALED);
    if let Ok(data) = fs::read(&path) {
        return match vault.unseal(id, &data) {
            Some(text) => parse_records(&text),
            None => {
                // Edited or copied from elsewhere: set it aside, do not erase.
                let _ = fs::rename(&path, folder.join("records.rejected"));
                Vec::new()
            }
        };
    }
    // Plain records from an older version are taken over once.
    let Ok(text) = fs::read_to_string(folder.join(PLAIN)) else {
        return Vec::new();
    };
    if !vault.fresh {
        return Vec::new();
    }
    let records = parse_records(&text);
    if write_records(vault, folder, id, &records).is_ok() {
        let _ = fs::remove_file(folder.join(PLAIN));
    }
    records
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_accounts_survive_a_reload() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target/profile-test-temp")
            .join(format!(
                "{}-{}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
            ));
        fs::create_dir_all(&root).expect("create isolated profile test directory");
        let mut profiles = Profiles::load(Some(root.clone()), "");
        assert!(
            profiles.vault.is_some(),
            "initialize encrypted profile storage in {}",
            root.display()
        );
        profiles.add("Second");
        let record = Record {
            map: "abc".into(),
            time: 1_700_000_000,
            score: 987_654,
            accuracy: 0.9876,
            combo: 321,
            rank: "S".into(),
            health: 0.8,
            rate: 1.0,
            failed: false,
            mods: String::new(),
            label: "Song [Hard]".into(),
            creator: "Mapper".into(),
            counts: vec![(HitResult::Perfect, 300), (HitResult::Miss, 2)],
            pauses: Some((2, 37.5)),
            replay_id: None,
        };
        profiles.add_record(record.clone());
        let inputs = vec![
            Input { time: -12.5, column: 0, pressed: true },
            Input { time: 940.25, column: 0, pressed: false },
        ];
        profiles.save_replay(&record, &inputs);
        assert_eq!(profiles.load_replay(1, &record), Some(inputs.clone()));
        assert_eq!(profiles.load_replay(0, &record), None);
        let id = profiles.current().id.clone();
        let reloaded = Profiles::load(Some(root.clone()), &id);
        assert_eq!(reloaded.current().name, "Second");
        assert_eq!(reloaded.load_replay(1, &record), Some(inputs.clone()));
        assert_eq!(reloaded.records_for("abc"), vec![(1, record.clone())]);
        // New plays with identical score/time must not replace each other.
        let mut first = record.clone();
        first.map = chart_key_text("test chart\n");
        first.replay_id = new_replay_id();
        let mut second = first.clone();
        second.replay_id = new_replay_id();
        assert_ne!(first.replay_id, second.replay_id);
        profiles.save_replay(&first, &inputs);
        profiles.add_record(first.clone());
        profiles.save_replay(&second, &[]);
        profiles.add_record(second.clone());
        // Even an accidental repeat of an ID never overwrites the first file.
        profiles.save_replay(&first, &[]);
        let reloaded = Profiles::load(Some(root.clone()), &id);
        assert_eq!(reloaded.load_replay(1, &first), Some(inputs));
        assert_eq!(reloaded.load_replay(1, &second), Some(Vec::new()));
        assert_eq!(reloaded.records_for_chart(&first.map, Some("abc")).len(), 3);
        assert!(root.join(&id).join("replays").join(replay_name(&first).unwrap()).is_file());
        assert!(root.join(&id).join("replays").join(replay_name(&record).unwrap()).is_file());
        // The file is unreadable as text, and an edited copy is rejected.
        let file = root.join(&id).join(SEALED);
        let mut bytes = fs::read(&file).unwrap();
        assert!(!bytes.windows(4).any(|part| part == b"Song"));
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        fs::write(&file, bytes).unwrap();
        let tampered = Profiles::load(Some(root.clone()), &id);
        assert!(tampered.records_for("abc").is_empty());
        assert!(root.join(&id).join("records.rejected").is_file());
        fs::remove_dir_all(root).expect("remove isolated profile test directory");
    }

    #[test]
    fn dates_are_formatted() {
        assert_eq!(date_label(0), "1970-01-01");
        assert_eq!(date_label(1_709_164_800), "2024-02-29");
    }

    #[test]
    fn chart_identity_normalizes_transport_not_revisions() {
        assert_eq!(chart_key_text("a\nb\n"), chart_key_text("\u{feff}a\r\nb\r\n"));
        assert_eq!(chart_key_text("a\nb"), chart_key_text("a\nb\n"));
        assert_ne!(chart_key_text("a\nb\n"), chart_key_text("a\nc\n"));
        assert_eq!(chart_key_text("chart").len(), 71);
    }

    #[test]
    fn old_and_new_record_formats_round_trip_and_replay_paths_are_local() {
        let old = "abc\t1700000000\t100\t1\t2\tX\t1\t1\tfalse\t\tSong\tMapper\tPerfect:2";
        let mut record = Record::from_line(old).unwrap();
        assert_eq!(record.to_line(), old);
        assert!(record.pauses.is_none() && record.replay_id.is_none());
        record.pauses = Some((1, 2.5));
        assert_eq!(Record::from_line(&record.to_line()), Some(record.clone()));
        record.map = chart_key_text("test");
        record.replay_id = new_replay_id();
        assert!(record.replay_id.is_some());
        assert_eq!(Record::from_line(&record.to_line()), Some(record.clone()));
        record.pauses = None;
        assert_eq!(Record::from_line(&record.to_line()), Some(record.clone()));
        record.replay_id = Some("../bad".into());
        assert!(replay_name(&record).is_none());
        assert!(Record::from_line(&record.to_line()).is_none());
        record.replay_id = new_replay_id();
        record.map = "../outside".into();
        assert!(replay_name(&record).is_none());
    }
}
