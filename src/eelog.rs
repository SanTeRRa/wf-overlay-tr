//! `%LOCALAPPDATA%\Warframe\EE.log` dosyasını SALT OKUNUR izler.
//! Oyunun kendi yazdığı log satırlarından relic ödül ekranının açıldığını anlarız.
//! Dosya paylaşımlı okuma ile açılır; oyuna, belleğine veya dosyalarına yazılmaz.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(250);
/// Aynı ödül ekranı için birden fazla satır gelir; tek tetikleme yeter.
const DEBOUNCE: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Görev için relic seçildi, ör. "Lith C15 Relic [RADIANT]".
    Equip(String),
    /// Relic ödül seçimi ekranı açıldı (relic bu anda harcanır).
    Rewards,
    /// Görev oturumu kapandı.
    Closed,
}

/// Oyunun kendi log satırları. "Relic timer closed" ödül ekranı AÇILIRKEN yazılır, kapanışı göstermez.
pub fn classify(line: &str) -> Option<Event> {
    const EQUIP: &str = "want to equip ";
    if line.contains("Pause countdown done") || line.contains("Got rewards") {
        Some(Event::Rewards)
    } else if line.contains("MatchingService::EndSession") {
        Some(Event::Closed)
    } else if let Some(start) = line.find(EQUIP) {
        let rest = &line[start + EQUIP.len()..];
        let end = rest.find(" for this mission")?;
        let relic = rest[..end].trim();
        relic.contains("Relic").then(|| Event::Equip(relic.to_owned()))
    } else {
        None
    }
}

pub fn path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Warframe").join("EE.log"))
}

/// Yeni eklenen satırları okuyan küçük takipçi. Oyun yeniden başlayıp dosya küçülürse baştan okur.
pub struct Tail {
    path: PathBuf,
    offset: u64,
    rest: String,
}

impl Tail {
    /// Mevcut içeriği atlar: yalnızca bundan sonra yazılan satırlar ilgilendirir.
    pub fn at_end(path: PathBuf) -> Self {
        let offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self { path, offset, rest: String::new() }
    }

    pub fn read_lines(&mut self) -> std::io::Result<Vec<String>> {
        let mut file = File::open(&self.path)?;
        let len = file.metadata()?.len();
        if len < self.offset {
            self.offset = 0;
            self.rest.clear();
        }
        if len == self.offset {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::with_capacity((len - self.offset) as usize);
        file.take(len - self.offset).read_to_end(&mut bytes)?;
        self.offset += bytes.len() as u64;
        self.rest.push_str(&String::from_utf8_lossy(&bytes));
        let mut lines: Vec<String> = self.rest.split('\n').map(|l| l.trim_end_matches('\r').to_owned()).collect();
        self.rest = lines.pop().unwrap_or_default();
        Ok(lines)
    }
}

/// Arka plan iş parçacığında log'u izler; `on_event` her ödül ekranı / kapanışta çağrılır,
/// `on_status` log bulunup bulunmadığını bildirir.
pub fn watch(on_event: impl Fn(Event) + Send + 'static, on_status: impl Fn(bool) + Send + 'static) {
    std::thread::spawn(move || {
        let Some(path) = path() else {
            on_status(false);
            return;
        };
        let mut tail: Option<Tail> = None;
        let mut last_rewards: Option<Instant> = None;
        let mut found = None;
        loop {
            let exists = path.exists();
            if found != Some(exists) {
                found = Some(exists);
                on_status(exists);
            }
            if exists {
                let tail = tail.get_or_insert_with(|| Tail::at_end(path.clone()));
                if let Ok(lines) = tail.read_lines() {
                    for line in lines {
                        match classify(&line) {
                            Some(Event::Rewards) => {
                                if last_rewards.is_none_or(|at| at.elapsed() > DEBOUNCE) {
                                    last_rewards = Some(Instant::now());
                                    on_event(Event::Rewards);
                                }
                            }
                            Some(event) => on_event(event),
                            None => {}
                        }
                    }
                }
            } else {
                tail = None;
            }
            std::thread::sleep(POLL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn classifies_trigger_lines() {
        assert_eq!(classify("1234.5 Script [Info]: ProjectionRewardChoice.lua: Got rewards"), Some(Event::Rewards));
        assert_eq!(classify("88.1 Sys [Info]: Pause countdown done"), Some(Event::Rewards));
        assert_eq!(classify("99.0 Script [Info]: ProjectionsCountdown.lua: Relic timer closed"), None);
        assert_eq!(classify("864.472 Net [Info]: MatchingService::EndSession"), Some(Event::Closed));
        let equip = "2295.292 Script [Info]: Dialog.lua: Dialog::CreateOkCancel(description=Are you sure you want to equip \
                     Lith C15 Relic [RADIANT] for this mission? It will be consumed if you seal the Void Fissure and extract., title=";
        assert_eq!(classify(equip), Some(Event::Equip("Lith C15 Relic [RADIANT]".into())));
        assert_eq!(classify("984.476 Sys [Info]: Finished new region"), None);
    }

    #[test]
    fn tail_reads_only_new_complete_lines_and_handles_restart() {
        let path = std::env::temp_dir().join(format!("wf-overlay-tr-test-{}.log", std::process::id()));
        std::fs::write(&path, "old line\n").unwrap();
        let mut tail = Tail::at_end(path.clone());
        assert!(tail.read_lines().unwrap().is_empty());
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "first\r\nsecond part").unwrap();
        assert_eq!(tail.read_lines().unwrap(), vec!["first"]);
        writeln!(file, " done").unwrap();
        assert_eq!(tail.read_lines().unwrap(), vec!["second part done"]);
        drop(file);
        std::fs::write(&path, "new\n").unwrap();
        assert_eq!(tail.read_lines().unwrap(), vec!["new"]);
        let _ = std::fs::remove_file(path);
    }
}
