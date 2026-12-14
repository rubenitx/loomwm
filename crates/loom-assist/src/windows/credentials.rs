use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
};

use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    },
    core::PCWSTR,
};
use zeroize::Zeroize;

use crate::{
    Provider,
    keys::{Protection, Storage},
};

pub struct EncryptedFiles(pub PathBuf);

impl EncryptedFiles {
    fn path(&self, provider: Provider) -> PathBuf {
        self.0
            .join(format!("assistant-{}.dpapi", provider.binary()))
    }
}

impl Storage for EncryptedFiles {
    fn read(&self, provider: Provider) -> io::Result<Option<Vec<u8>>> {
        let file = match fs::File::open(self.path(provider)) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        let mut bytes = Vec::new();
        file.take(32_769).read_to_end(&mut bytes)?;
        if bytes.is_empty() || bytes.len() > 32_768 {
            return Err(io::Error::other("Invalid encrypted API key file"));
        }
        Ok(Some(bytes))
    }

    fn write(&self, provider: Provider, encrypted: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        let mut temporary = tempfile::NamedTempFile::new_in(&self.0)?;
        temporary.write_all(encrypted)?;
        temporary.as_file().sync_all()?;
        temporary
            .persist(self.path(provider))
            .map_err(|error| error.error)?;
        Ok(())
    }

    fn remove(&self, provider: Provider) -> io::Result<()> {
        match fs::remove_file(self.path(provider)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

pub struct Dpapi;

impl Protection for Dpapi {
    fn encrypt(&self, plain: &[u8]) -> io::Result<Vec<u8>> {
        dpapi(plain, false)
    }
    fn decrypt(&self, encrypted: &[u8]) -> io::Result<Vec<u8>> {
        dpapi(encrypted, true)
    }
}

fn dpapi(input: &[u8], decrypt: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: input
            .len()
            .try_into()
            .map_err(|_| io::Error::other("API key data too large"))?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI reads the input blob and allocates its output with LocalAlloc.
    unsafe {
        if decrypt {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
        .map_err(|_| io::Error::other("Windows could not protect or unlock this API key"))?;
        if output.pbData.is_null() {
            return Err(io::Error::other("Windows returned no API key data"));
        }
        let data = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let bytes = data.to_vec();
        data.zeroize();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(bytes)
    }
}
