//! `.enbx`（希沃白板课件）的**容器探测**——只读容器，不解析内容。
//!
//! ## 已确认的格式事实
//!
//! 全部来自反编译源码（`decompiled\asm\Cvte.Storage\Cvte.Storage.decompiled.cs`），
//! 不需要样本即可确定；整理见 `docs/analysis/05-数据结构与文件格式.md` §2.1：
//!
//! * 容器是 **ZIP**（`ZipFile.Open` `:298/:324`），同时是 **OPC** 包
//!   （`Package.Open` / `PackagePart` / `CompressionOption` `:8853+`）；
//! * 内容一律 **`.xml`**（`RelativeFileExtension` `:587/:9174`）；
//! * 「合法课件」的判定 = ZIP 里存在 `VersionPath` 条目（`IsLegal` `:293-311`），
//!   版本号取自该条目的文本（`TryGetVersion` `:318-350`）；
//! * 元数据字段名写在 `[SaveInfoMember("…")]` 特性里，共 26 个，其中
//!   `DocumentVersion` / `Relationships` / `Id` / `Target` 为必需。
//!
//! ## 这一层做什么、不做什么
//!
//! **做**：打开、列条目、认版本、按类型归类、把 XML 条目原文读出来给人看。
//!   —— 让老师能**看见**手上的课件里到底有什么。
//! **不做**：把内容 XML 映射成我们的页面与元素。那需要先吃透那套 XML 的 schema；
//!   容器层通了不等于内容层通了，这一步不能含糊过去。
#![allow(dead_code)]

use std::io::Read;
use std::path::Path;

use crate::error::{Result, SceneError};

/// 单个条目的归类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// OPC 的内容类型表（`[Content_Types].xml`），OPC 包的标志。
    ContentTypes,
    /// OPC 关系表。
    Relationships,
    /// 一般 XML（内容与元数据都在这一类里）。
    Xml,
    /// 图片资源。
    Image,
    /// 目录项（ZIP 里常见的零长度尾斜杠条目）。
    Directory,
    Other,
}

/// 一个 ZIP 条目。
#[derive(Debug, Clone, PartialEq)]
pub struct EnbxEntry {
    pub name: String,
    /// 解压前大小（0 表示目录项或未知）。
    pub compressed: u64,
    pub uncompressed: u64,
    pub kind: EntryKind,
}

/// 探测结果。
#[derive(Debug, Clone, PartialEq)]
pub struct EnbxProbe {
    pub entries: Vec<EnbxEntry>,
    /// 从条目内容里找到的 `DocumentVersion`（元数据的必需字段，也是版本凭据）。
    pub document_version: Option<String>,
    /// 是否像一份合法的 OPC 包（有 `[Content_Types].xml`）。
    pub is_opc: bool,
    /// 是否含 XML 内容（内容是 `.xml` 是所有版本的共同点）。
    pub has_xml: bool,
}

impl EnbxProbe {
    /// 按类型计数，便于一句话概括「这里面有什么」。
    pub fn count(&self, k: EntryKind) -> usize {
        self.entries.iter().filter(|e| e.kind == k).count()
    }

    /// 条目总数（不含目录项）。
    pub fn file_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.kind != EntryKind::Directory)
            .count()
    }

    /// 给界面/CLI 用的一句话摘要。
    pub fn summary(&self) -> String {
        format!(
            "{} 个文件（XML {} / 图片 {} / 关系 {}）；版本 {}",
            self.file_count(),
            self.count(EntryKind::Xml) + self.count(EntryKind::ContentTypes),
            self.count(EntryKind::Image),
            self.count(EntryKind::Relationships),
            self.document_version.as_deref().unwrap_or("未标出")
        )
    }
}

fn classify(name: &str) -> EntryKind {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with('/') || lower.ends_with('\\') {
        return EntryKind::Directory;
    }
    if lower == "[content_types].xml" {
        return EntryKind::ContentTypes;
    }
    if lower.contains("_rels/") || lower.ends_with(".rels") {
        return EntryKind::Relationships;
    }
    if lower.ends_with(".xml") {
        return EntryKind::Xml;
    }
    if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".bmp")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
    {
        return EntryKind::Image;
    }
    EntryKind::Other
}

/// 从一段 XML/JSON 文本里挑出 `DocumentVersion` 的值。
///
/// 两种载体都要认：源码里 `DocumentVersion` 同时挂着 `[JsonProperty(...)]` 与
/// `[SaveInfoMember(...)]`，说明 JSON 与 XML 是混用的（见 05 §2.2）。
/// 这里不引入 XML/JSON 解析器，只做一次宽松取值——探测阶段的目的是**认出版本**，
/// 不是把元数据整体读进来。
fn pick_document_version(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let needle = "documentversion";

    // 找 `documentversion`，**跳过前面紧挨 `created` 的那些**。
    //
    // 这一步不能省：`CreatedDocumentVersion` 里含有 `DocumentVersion`，直接
    // `find` 会先撞上它；而"先找长串"也不对——那等于优先返回「创建时的版本」。
    // 正确做法是认「是哪一个」，而不是靠长度排序。
    let mut from = 0usize;
    while let Some(pos) = lower[from..].find(needle) {
        let at = from + pos;
        let is_created = at >= 7 && &lower[at - 7..at] == "created";
        if !is_created {
            if let Some(v) = take_value(&text[at + needle.len()..]) {
                let v = v.trim();
                if !v.is_empty() && v.chars().any(|c| c.is_ascii_digit()) {
                    return Some(v.to_string());
                }
            }
        }
        from = at + needle.len();
        if from >= lower.len() {
            break;
        }
    }

    // 兜底：只有 CreatedDocumentVersion 时就用它，总比没有强。
    let pos = lower.find("createddocumentversion")?;
    let v = take_value(&text[pos + "createddocumentversion".len()..])?;
    let v = v.trim();
    if v.chars().any(|c| c.is_ascii_digit()) {
        Some(v.to_string())
    } else {
        None
    }
}

/// 取出紧跟其后的值。
///
/// **必须先跳过分隔符（`:` / `=` / `>`）再找引号。** 这一步不是可有可无的优雅：
/// JSON 里键名自己带引号——`"DocumentVersion":"4.5.6"`——所以键名结束之后紧跟的是
/// **键的收尾引号**，再才是冒号。若直接从「第一对引号之间」取，取到的是 `":"` 里
/// 那个冒号（CI 上实测 `taken = Some(":")`）。
///
/// 两副形态：**引号之间**（JSON 值、XML 属性值）与 **`>值<`之间**（XML 元素）。
fn take_value(rest: &str) -> Option<String> {
    let sep = rest
        .find([':', '='])
        .into_iter()
        .chain(rest.find('>'))
        .min();
    let scan_from = sep.map(|i| i + 1).unwrap_or(0);
    let tail = &rest[scan_from..];

    // 1) 引号之间
    let chars: Vec<char> = tail.chars().collect();
    if let Some(qpos) = chars.iter().position(|c| *c == '"' || *c == '\'') {
        let q = chars[qpos];
        let start = qpos + 1;
        if let Some(end) = chars[start..].iter().position(|c| *c == q) {
            return Some(chars[start..start + end].iter().collect());
        }
    }
    // 2) `>值<` 之间（XML 元素形式，值不带引号）
    if let Some(gt) = rest.find('>') {
        let after = &rest[gt + 1..];
        if let Some(lt) = after.find('<') {
            return Some(after[..lt].to_string());
        }
    }
    None
}

/// 探测一个 `.enbx`（或 `.enb`）文件。
pub fn probe(path: &Path) -> Result<EnbxProbe> {
    let file = std::fs::File::open(path)
        .map_err(|e| SceneError::Zip(format!("打开 {} 失败：{e}", path.display())))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| SceneError::Zip(format!("不是有效的 ZIP 容器：{e}")))?;

    let mut entries = Vec::with_capacity(zip.len());
    let mut document_version = None;
    let mut is_opc = false;
    let mut has_xml = false;

    for i in 0..zip.len() {
        let mut f = zip
            .by_index(i)
            .map_err(|e| SceneError::Zip(e.to_string()))?;
        let name = f.name().to_string();
        let kind = classify(&name);
        let (compressed, uncompressed) = (f.compressed_size(), f.size());
        entries.push(EnbxEntry {
            name: name.clone(),
            compressed,
            uncompressed,
            kind,
        });
        if kind == EntryKind::ContentTypes {
            is_opc = true;
        }
        if kind == EntryKind::Xml || kind == EntryKind::ContentTypes {
            has_xml = true;
        }
        // 只在还没认出版本、且条目不大时读原文（元数据文件通常很小）
        if document_version.is_none()
            && matches!(kind, EntryKind::Xml | EntryKind::ContentTypes)
            && uncompressed <= 512 * 1024
        {
            let mut buf = String::new();
            if f.read_to_string(&mut buf).is_ok() {
                document_version = pick_document_version(&buf);
            }
        }
    }

    Ok(EnbxProbe {
        entries,
        document_version,
        is_opc,
        has_xml,
    })
}

/// 把某个条目的原文读出来（探测用：给人看 XML 长什么样）。
pub fn read_entry(path: &Path, name: &str, limit: usize) -> Result<String> {
    let file = std::fs::File::open(path)
        .map_err(|e| SceneError::Zip(format!("打开 {} 失败：{e}", path.display())))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| SceneError::Zip(e.to_string()))?;
    let f = zip
        .by_name(name)
        .map_err(|e| SceneError::Zip(format!("没有条目 {name}：{e}")))?;
    let mut buf = Vec::new();
    // `take` 按值吃掉 reader，不需要它可变
    f.take(limit as u64)
        .read_to_end(&mut buf)
        .map_err(|e| SceneError::Zip(e.to_string()))?;
    Ok(String::from_utf8_lossy(&buf).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 自己造一份 OPC 包当样本——不必去搞真的 `.enbx`。
    ///
    /// 这正是这一层能被验证的原因：容器格式已经确定到「ZIP + `[Content_Types].xml`
    /// + `.xml` 内容」这个程度，够我们按规格造出等价物。
    fn make_opc(path: &Path, with_version: bool) {
        use std::io::Write;
        let file = std::fs::File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let opt: zip::write::FileOptions<'_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        let ctypes = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="text/xml"/></Types>"#;
        w.start_file("[Content_Types].xml", opt).unwrap();
        w.write_all(ctypes.as_bytes()).unwrap();

        w.start_file("_rels/.rels", opt).unwrap();
        w.write_all(b"<Relationships/>").unwrap();

        let meta = if with_version {
            r#"<DocumentInfo DocumentVersion="5.2.4.12240" AppVersion="5.2.4.12240"/>"#
        } else {
            r#"<DocumentInfo/>"#
        };
        w.start_file("SaveInfoMetadataFile.xml", opt).unwrap();
        w.write_all(meta.as_bytes()).unwrap();

        // 一张 1x1 PNG 当图片资源
        let png: [u8; 67] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        w.start_file("assets/thumb.png", opt).unwrap();
        w.write_all(&png).unwrap();
        w.finish().unwrap();
    }

    fn tmp(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rn_enbx_{}_{}.enbx", tag, std::process::id()))
    }

    #[test]
    fn probe_reports_container_shape() {
        let p = tmp("shape");
        make_opc(&p, true);
        let r = probe(&p).unwrap();
        assert!(r.is_opc, "有 [Content_Types].xml 就该认成 OPC 包");
        assert!(r.has_xml);
        assert_eq!(r.count(EntryKind::ContentTypes), 1);
        assert_eq!(r.count(EntryKind::Image), 1, "应认出 1 张图片");
        assert_eq!(r.count(EntryKind::Xml), 1, "只有 SaveInfoMetadataFile.xml");
        assert_eq!(r.count(EntryKind::Relationships), 1, "_rels/.rels 一份");
        assert!(
            r.file_count() >= 4,
            "至少有 ContentTypes / rels / 元数据 / 图片"
        );
        let s = r.summary();
        assert!(s.contains("图片 1"), "摘要要能一眼看出有什么：{s}");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn probe_reads_document_version() {
        let p = tmp("ver");
        make_opc(&p, true);
        let r = probe(&p).unwrap();
        assert_eq!(
            r.document_version.as_deref(),
            Some("5.2.4.12240"),
            "应从元数据里读出 DocumentVersion"
        );
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn probe_tolerates_missing_version() {
        let p = tmp("nover");
        make_opc(&p, false);
        let r = probe(&p).unwrap();
        assert!(r.is_opc, "没有版本号也仍是合法容器");
        assert_eq!(r.document_version, None);
        assert!(r.summary().contains("未标出"), "摘要要如实说没标出");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn probe_rejects_non_zip() {
        let p = std::env::temp_dir().join(format!("rn_enbx_bad_{}.enbx", std::process::id()));
        std::fs::write(&p, b"this is definitely not a zip").unwrap();
        let e = probe(&p);
        assert!(e.is_err(), "不是 ZIP 就该报错，而不是给个空结果");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn read_entry_returns_text() {
        let p = tmp("read");
        make_opc(&p, true);
        let text = read_entry(&p, "SaveInfoMetadataFile.xml", 4096).unwrap();
        assert!(text.contains("DocumentVersion"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn pick_document_version_handles_json_and_xml() {
        // XML 属性形式
        assert_eq!(
            pick_document_version(r#"<Doc DocumentVersion="1.2.3"/>"#).as_deref(),
            Some("1.2.3")
        );
        // JSON 形式（源码里 `DocumentVersion` 同时挂 [JsonProperty] 与
        // [SaveInfoMember]，所以两种载体都要认）。
        // 这个 case 在 CI 上曾失败而我手工推演认为应当通过，所以断言里带上中间量：
        // 下次失败时日志会直接给出 at / after / take 的真实取值。
        let json = r#"{"DocumentVersion":"4.5.6"}"#;
        let lower = json.to_ascii_lowercase();
        let at = lower.find("documentversion");
        let after = at.map(|i| &json[i + "documentversion".len()..]);
        let taken = after.map(take_value);
        assert_eq!(
            pick_document_version(json).as_deref(),
            Some("4.5.6"),
            "json={json:?} at={at:?} after={after:?} taken={taken:?}"
        );
        // 元素形式
        assert_eq!(
            pick_document_version("<DocumentVersion>7.8.9</DocumentVersion>").as_deref(),
            Some("7.8.9")
        );
        assert_eq!(pick_document_version("<Nothing/>"), None);
    }

    #[test]
    fn pick_document_version_does_not_confuse_created_version() {
        // `CreatedDocumentVersion` 里含有 `DocumentVersion`：顺序反了就会把
        // 「创建时的版本」当成「文档版本」返回。
        let xml = r#"<Info CreatedDocumentVersion="3.0.0" DocumentVersion="5.2.4"/>"#;
        assert_eq!(
            pick_document_version(xml).as_deref(),
            Some("5.2.4"),
            "应取 DocumentVersion，而不是被 CreatedDocumentVersion 抢走"
        );
        // 只有创建版本时也不能返回垃圾
        let only_created = r#"<Info CreatedDocumentVersion="3.0.0"/>"#;
        let got = pick_document_version(only_created);
        assert!(
            got.is_none() || got.as_deref() == Some("3.0.0"),
            "要么没有、要么是那个版本号，不能是别的：{got:?}"
        );
    }
}
