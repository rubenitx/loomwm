use std::io;

use zeroize::Zeroizing;

use crate::Provider;

pub trait Storage {
    fn read(&self, provider: Provider) -> io::Result<Option<Vec<u8>>>;
    fn write(&self, provider: Provider, encrypted: &[u8]) -> io::Result<()>;
    fn remove(&self, provider: Provider) -> io::Result<()>;
}

pub trait Protection {
    fn encrypt(&self, plain: &[u8]) -> io::Result<Vec<u8>>;
    fn decrypt(&self, encrypted: &[u8]) -> io::Result<Vec<u8>>;
}

pub struct Key(Zeroizing<String>);

impl Key {
    pub fn parse(raw: &str) -> io::Result<Self> {
        let raw = raw.trim();
        if !(8..=4096).contains(&raw.len()) || !raw.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Paste a valid API key without spaces.",
            ));
        }
        Ok(Self(Zeroizing::new(raw.into())))
    }

    pub fn from_paste(raw: String) -> io::Result<Self> {
        Self::parse(&Zeroizing::new(raw))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn masked(&self) -> String {
        format!("••••{}", &self.0[self.0.len() - 4..])
    }
}

pub struct Keyring<'a> {
    storage: &'a dyn Storage,
    protection: &'a dyn Protection,
}

impl<'a> Keyring<'a> {
    pub fn new(storage: &'a dyn Storage, protection: &'a dyn Protection) -> Self {
        Self {
            storage,
            protection,
        }
    }

    pub fn load(&self, provider: Provider) -> io::Result<Option<Key>> {
        let Some(encrypted) = self.storage.read(provider)? else {
            return Ok(None);
        };
        let bytes = Zeroizing::new(self.protection.decrypt(&encrypted)?);
        let raw =
            std::str::from_utf8(&bytes).map_err(|_| io::Error::other("Invalid stored API key"))?;
        Key::parse(raw).map(Some)
    }

    pub fn save(&self, provider: Provider, raw: &str) -> io::Result<String> {
        let key = Key::parse(raw)?;
        let encrypted = self.protection.encrypt(key.as_str().as_bytes())?;
        self.storage.write(provider, &encrypted)?;
        Ok(key.masked())
    }

    pub fn remove(&self, provider: Provider) -> io::Result<()> {
        self.storage.remove(provider)
    }
}
