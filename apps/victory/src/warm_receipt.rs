//! A warm-done entry is not proof of native-library contents. Bind receipts to both.
use std::path::Path;
pub(super) fn input(identity: &str, keys: impl Iterator<Item=impl AsRef<str>>) -> String {
    let mut h=blake3::Hasher::new();h.update(b"rakasa-library-receipt-v1");h.update(identity.as_bytes());
    for key in keys {let b=key.as_ref().as_bytes();h.update(&(b.len() as u64).to_le_bytes());h.update(b);}
    h.finalize().to_hex().to_string()
}
fn blob(dir:&Path)->Option<String> {
    let next=dir.join("host-pipelines.next");
    let path=if next.exists(){next}else{dir.join("host-pipelines.bin")};
    let bytes=std::fs::read(path).ok()?;
    (!bytes.is_empty()).then(||blake3::hash(&bytes).to_hex().to_string())
}
pub(super) fn valid(dir:&Path,key:&str)->bool {
    let Some(blob)=blob(dir) else{return false};
    let Ok(text)=std::fs::read_to_string(dir.join("preload-library-receipt-v1.txt")) else{return false};
    text==format!("{key}\n{blob}\n")
}
pub(super) fn save(dir:&Path,key:&str)->std::io::Result<()> {
    let blob=blob(dir).ok_or_else(||std::io::Error::other("no saved native library"))?;
    let path=dir.join("preload-library-receipt-v1.txt");
    let temp=path.with_extension(format!("tmp-{}",std::process::id()));
    std::fs::write(&temp,format!("{key}\n{blob}\n"))?;
    std::fs::rename(temp,path)
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn only_the_same_inputs_and_saved_blob_can_skip_population() {
        let d=std::env::temp_dir().join(format!("victory-receipt-test-{}",std::process::id()));let p=d.as_path();std::fs::create_dir_all(p).unwrap();
        std::fs::write(p.join("host-pipelines.bin"),b"library").unwrap();
        let key=input("driverA",["one","two"].into_iter());
        assert!(!valid(p,&key));save(p,&key).unwrap();assert!(valid(p,&key));
        assert!(!valid(p,&input("driverB",["one","two"].into_iter())));
        assert!(!valid(p,&input("driverA",["two","one"].into_iter())));
        std::fs::write(p.join("host-pipelines.bin"),b"corrupt").unwrap();assert!(!valid(p,&key));
        std::fs::remove_dir_all(p).unwrap();
    }
}
