//! `.rnote` 课件容器格式。
//!
//! 结构（zip）：
//! ```text
//! rnote.json                 格式描述 + 版本 + 校验
//! deck.json.zst              zstd 压缩的 Deck（含全部页与元素）
//! assets/<内容哈希>.<ext>     原始资源字节，按内容哈希去重
//! ```
//! 设计取舍：不用 zip 内置压缩压 deck（zstd 对 JSON 压缩率更高且更快），
//! 资源保持原样存储，避免二次编码损失与解压耗时。

use crate::assets::AssetStore;
use crate::error::{Result, SceneError};
use crate::scene::Scene;
use rustynote_foundation::Deck;
use std::io::{Read, Write};
use std::path::Path;

/// 容器魔数（写在 zip 的 `rnote.json` 里，便于人类排查）。
pub const FORMAT_NAME: &str = "rustynote-deck";
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub app: String,
    pub app_version: String,
    pub protocol: u32,
    /// 页数 / 元素数 / 资源数，打开前即可展示。
    pub pages: usize,
    pub elements: usize,
    pub assets: usize,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    /// deck.json.zst 的 sha256（十六进制），用于完整性校验。
    pub deck_sha256: String,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            format: FORMAT_NAME.into(),
            version: FORMAT_VERSION,
            app: "RustyNote".into(),
            app_version: rustynote_foundation::VERSION.into(),
            protocol: rustynote_foundation::PROTOCOL_VERSION,
            pages: 0,
            elements: 0,
            assets: 0,
            title: String::new(),
            author: "DFFurina".into(),
            created_at: 0,
            updated_at: 0,
            deck_sha256: String::new(),
        }
    }
}

/// deck 的序列化负载。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct DeckPayload {
    deck: Deck,
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b);
    h.finalize().iter().map(|x| format!("{x:02x}")).collect()
}

/// 写出 `.rnote`。
pub fn save(scene: &Scene, path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_extension("rnote.tmp");
    write_archive(scene, &tmp)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn write_archive(scene: &Scene, path: &Path) -> Result<()> {
    let file = std::fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let opt: zip::write::FileOptions<'_, ()> =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);

    // 1) deck.json.zst
    let payload = DeckPayload {
        deck: scene.deck().clone(),
    };
    let json = serde_json::to_vec(&payload)?;
    let compressed = zstd::stream::encode_all(json.as_slice(), 9)?;
    let deck_sha = sha256_hex(&compressed);

    // 2) manifest
    let mut elements = 0usize;
    for p in &scene.deck().pages {
        elements += p.elements.len();
    }
    let manifest = Manifest {
        pages: scene.deck().pages.len(),
        elements,
        assets: scene.assets().len(),
        title: scene.deck().title.clone(),
        author: scene.deck().author.clone(),
        created_at: scene.deck().created_at,
        updated_at: scene.deck().updated_at,
        deck_sha256: deck_sha,
        ..Default::default()
    };
    let mj = serde_json::to_vec_pretty(&manifest)?;

    zip.start_file("rnote.json", opt)
        .map_err(|e| SceneError::Zip(e.to_string()))?;
    zip.write_all(&mj)?;
    zip.start_file("deck.json.zst", opt)
        .map_err(|e| SceneError::Zip(e.to_string()))?;
    zip.write_all(&compressed)?;

    // 3) 资源
    for r in scene.assets().refs() {
        zip.start_file(format!("assets/{}", r.file), opt)
            .map_err(|e| SceneError::Zip(e.to_string()))?;
        if let Some(raw) = scene.assets().raw(&r.key) {
            zip.write_all(raw)?;
        } else if let Some(dir) = scene.assets().dir() {
            let p = dir.join(&r.file);
            if p.exists() {
                let bytes = std::fs::read(&p)?;
                zip.write_all(&bytes)?;
            }
        }
    }
    zip.finish().map_err(|e| SceneError::Zip(e.to_string()))?;
    Ok(())
}

/// 读入 `.rnote`。资源会解到 `cache_dir`（为空则只在内存保留）。
pub fn load(path: &Path, cache_dir: Option<&Path>) -> Result<Scene> {
    let file = std::fs::File::open(path)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| SceneError::Zip(e.to_string()))?;

    let mut manifest: Option<Manifest> = None;
    if let Ok(mut f) = zip.by_name("rnote.json") {
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        manifest = serde_json::from_str(&s).ok();
    }
    let m = manifest.ok_or_else(|| SceneError::BadFile("缺少 rnote.json".into()))?;
    if m.format != FORMAT_NAME {
        return Err(SceneError::BadFile(format!(
            "不是 RustyNote 课件：{}",
            m.format
        )));
    }
    if m.version > FORMAT_VERSION {
        return Err(SceneError::BadFile(format!(
            "课件版本 {} 高于本程序支持的 {}",
            m.version, FORMAT_VERSION
        )));
    }

    let mut compressed = Vec::new();
    zip.by_name("deck.json.zst")
        .map_err(|e| SceneError::BadFile(format!("缺少 deck.json.zst: {e}")))?
        .read_to_end(&mut compressed)?;
    if !m.deck_sha256.is_empty() {
        let got = sha256_hex(&compressed);
        if got != m.deck_sha256 {
            return Err(SceneError::BadFile(
                "课件内容校验失败（deck 哈希不符）".into(),
            ));
        }
    }
    let json = zstd::stream::decode_all(compressed.as_slice())?;
    let payload: DeckPayload = serde_json::from_slice(&json)?;

    // 资源：优先解到磁盘（大课件省内存），否则留在内存
    let mut assets = AssetStore::new();
    if let Some(dir) = cache_dir {
        let adir = dir.join("assets");
        std::fs::create_dir_all(&adir)?;
        for i in 0..zip.len() {
            let mut f = zip
                .by_index(i)
                .map_err(|e| SceneError::Zip(e.to_string()))?;
            let name = f.name().to_string();
            let Some(rel) = name.strip_prefix("assets/") else {
                continue;
            };
            if rel.is_empty() || rel.contains('/') || rel.starts_with('.') {
                continue;
            }
            let dst = adir.join(rel);
            if dst.exists() {
                continue;
            }
            let mut out = std::fs::File::create(&dst)?;
            std::io::copy(&mut f, &mut out)?;
        }
        assets.load_from_dir(&adir)?;
    } else {
        for i in 0..zip.len() {
            let mut f = zip
                .by_index(i)
                .map_err(|e| SceneError::Zip(e.to_string()))?;
            let name = f.name().to_string();
            let Some(rel) = name.strip_prefix("assets/") else {
                continue;
            };
            if rel.is_empty() || rel.contains('/') || rel.starts_with('.') {
                continue;
            }
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes)?;
            let ext = rel.rsplit('.').next().unwrap_or("bin");
            let r = rustynote_foundation::AssetRef {
                key: rel.to_string(),
                file: rel.to_string(),
                mime: crate::assets::mime_of(ext).to_string(),
                bytes: bytes.len() as u64,
            };
            assets.insert_raw_ref(r, bytes);
        }
    }

    let mut sc = Scene::from_deck(payload.deck, assets);
    sc.set_path(Some(path.to_path_buf()));
    sc.mark_clean();
    Ok(sc)
}

/// 只读清单（打开前预览用，不解析 deck）。
pub fn read_manifest(path: &Path) -> Result<Manifest> {
    let file = std::fs::File::open(path)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| SceneError::Zip(e.to_string()))?;
    let mut s = String::new();
    zip.by_name("rnote.json")
        .map_err(|_| SceneError::BadFile("缺少 rnote.json".into()))?
        .read_to_string(&mut s)?;
    serde_json::from_str(&s).map_err(SceneError::Json)
}

/// 用内存字节打开（用于从网络接收课件）。
pub fn load_bytes(bytes: &[u8], cache_dir: Option<&Path>) -> Result<Scene> {
    let cur = std::io::Cursor::new(bytes.to_vec());
    let mut zip = zip::ZipArchive::new(cur).map_err(|e| SceneError::Zip(e.to_string()))?;
    let mut manifest: Option<Manifest> = None;
    if let Ok(mut f) = zip.by_name("rnote.json") {
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        manifest = serde_json::from_str(&s).ok();
    }
    let m = manifest.ok_or_else(|| SceneError::BadFile("缺少 rnote.json".into()))?;
    if m.format != FORMAT_NAME {
        return Err(SceneError::BadFile(format!(
            "不是 RustyNote 课件：{}",
            m.format
        )));
    }
    let mut compressed = Vec::new();
    zip.by_name("deck.json.zst")
        .map_err(|e| SceneError::BadFile(format!("缺少 deck.json.zst: {e}")))?
        .read_to_end(&mut compressed)?;
    let json = zstd::stream::decode_all(compressed.as_slice())?;
    let payload: DeckPayload = serde_json::from_slice(&json)?;

    let mut assets = AssetStore::new();
    for i in 0..zip.len() {
        let mut f = zip
            .by_index(i)
            .map_err(|e| SceneError::Zip(e.to_string()))?;
        let name = f.name().to_string();
        let Some(rel) = name.strip_prefix("assets/") else {
            continue;
        };
        if rel.is_empty() || rel.contains('/') || rel.starts_with('.') {
            continue;
        }
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        let ext = rel.rsplit('.').next().unwrap_or("bin");
        let r = rustynote_foundation::AssetRef {
            key: rel.to_string(),
            file: rel.to_string(),
            mime: crate::assets::mime_of(ext).to_string(),
            bytes: b.len() as u64,
        };
        assets.insert_raw_ref(r, b);
    }
    if let Some(dir) = cache_dir {
        assets.set_dir(Some(dir.join("assets")));
    }
    Ok(Scene::from_deck(payload.deck, assets))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Bitmap;
    use rustynote_foundation::{PenStyle, Point, Rect, StrokePt};

    fn tmpdir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("rnote_fmt_{}_{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_scene() -> Scene {
        let mut s = Scene::new();
        s.set_title("单元测试课件");
        s.commit_stroke(
            vec![
                StrokePt::new(Point::new(1.0, 2.0), 0.5),
                StrokePt::new(Point::new(30.0, 40.0), 0.5),
            ],
            PenStyle::default(),
        );
        let bmp = Bitmap {
            width: 4,
            height: 4,
            rgba: vec![200; 64],
        };
        let png = bmp.encode_png().unwrap();
        s.add_image_bytes(&png, Rect::new(0.0, 0.0, 40.0, 40.0))
            .unwrap();
        s.add_page();
        s.commit_stroke(
            vec![
                StrokePt::new(Point::new(5.0, 5.0), 0.5),
                StrokePt::new(Point::new(50.0, 60.0), 0.5),
            ],
            PenStyle::default(),
        );
        s
    }

    #[test]
    fn save_load_roundtrip() {
        let d = tmpdir("rt");
        let p = d.join("a.rnote");
        let s = make_scene();
        save(&s, &p).unwrap();
        assert!(p.exists());
        let back = load(&p, None).unwrap();
        assert_eq!(back.deck().title, "单元测试课件");
        assert_eq!(back.page_count(), 2);
        assert_eq!(back.page(0).unwrap().elements.len(), 2);
        assert!(!back.is_dirty());
        assert_eq!(back.assets().len(), 1);
    }

    #[test]
    fn load_with_cache_extracts_assets() {
        let d = tmpdir("cache");
        let p = d.join("b.rnote");
        save(&make_scene(), &p).unwrap();
        let cache = d.join("cache");
        let back = load(&p, Some(&cache)).unwrap();
        assert!(cache.join("assets").is_dir());
        assert_eq!(back.assets().len(), 1);
        // 资源文件真的落盘了
        let n = std::fs::read_dir(cache.join("assets")).unwrap().count();
        assert_eq!(n, 1);
    }

    #[test]
    fn manifest_is_readable_without_full_parse() {
        let d = tmpdir("mf");
        let p = d.join("c.rnote");
        save(&make_scene(), &p).unwrap();
        let m = read_manifest(&p).unwrap();
        assert_eq!(m.format, FORMAT_NAME);
        assert_eq!(m.version, FORMAT_VERSION);
        assert_eq!(m.pages, 2);
        assert_eq!(m.assets, 1);
        assert_eq!(m.author, "DFFurina");
        assert_eq!(m.deck_sha256.len(), 64);
    }

    #[test]
    fn sha_mismatch_detected() {
        let d = tmpdir("sha");
        let p = d.join("d.rnote");
        let s = make_scene();
        save(&s, &p).unwrap();
        // 篡改 deck.json.zst
        let bytes = std::fs::read(&p).unwrap();
        let mut out = Vec::new();
        {
            let mut rd = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut out));
            let opt: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for i in 0..rd.len() {
                let mut f = rd.by_index(i).unwrap();
                let name = f.name().to_string();
                let mut b = Vec::new();
                f.read_to_end(&mut b).unwrap();
                if name == "deck.json.zst" {
                    let n = b.len() / 2;
                    b.truncate(n);
                }
                w.start_file(name, opt).unwrap();
                w.write_all(&b).unwrap();
            }
            w.finish().unwrap();
        }
        let p2 = d.join("e.rnote");
        std::fs::write(&p2, &out).unwrap();
        assert!(load(&p2, None).is_err());
    }

    #[test]
    fn bad_file_rejected() {
        let d = tmpdir("bad");
        let p = d.join("x.rnote");
        std::fs::write(&p, b"not a zip at all").unwrap();
        assert!(load(&p, None).is_err());
        assert!(read_manifest(&p).is_err());
    }

    #[test]
    fn load_bytes_works() {
        let d = tmpdir("bytes");
        let p = d.join("f.rnote");
        save(&make_scene(), &p).unwrap();
        let b = std::fs::read(&p).unwrap();
        let sc = load_bytes(&b, None).unwrap();
        assert_eq!(sc.page_count(), 2);
        assert_eq!(sc.assets().len(), 1);
    }

    #[test]
    fn empty_scene_saves() {
        let d = tmpdir("empty");
        let p = d.join("g.rnote");
        let s = Scene::new();
        save(&s, &p).unwrap();
        let m = read_manifest(&p).unwrap();
        assert_eq!(m.pages, 1);
        assert_eq!(m.elements, 0);
    }
}
