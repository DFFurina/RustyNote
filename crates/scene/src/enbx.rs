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

/// 关系表里的一条：把 part 指向另一个 part。
///
/// 关系表是 OPC 的骨架，也是元数据里**两个必需字段**（`Id` / `Target`）的宿主——
/// 所以「导入该从读关系表起步」不是猜的，是元数据 schema 逼出来的。
#[derive(Debug, Clone, PartialEq)]
pub struct Relationship {
    pub id: String,
    /// 关系类型 URI（末段通常是 `metadata` / `thumbnail` / `content` 之类）。
    pub rel_type: String,
    pub target: String,
}

impl Relationship {
    /// 关系类型 URI 的末段，用来一眼看出这条关系是干什么的。
    pub fn short_type(&self) -> &str {
        self.rel_type.rsplit('/').next().unwrap_or(&self.rel_type)
    }
}

/// 从一段属性文本里取 `name="value"` 的值。属性名大小写不敏感。
///
/// 先**定位属性名**再取值，且要求它前面是空白或 `<`——否则 `Target` 会命中
/// `SomeTarget` 的尾巴。这一条是从上一版的教训里来：直接抓「第一对引号之间」
/// 在别处踩过坑（JSON 的键名自带引号），所以这里先认名字、再认引号。
fn attr(text: &str, name: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let needle = name.to_ascii_lowercase();
    let mut from = 0usize;
    while let Some(pos) = lower[from..].find(&needle) {
        let at = from + pos;
        let before_ok = at == 0 || {
            let prev = lower.as_bytes()[at - 1] as char;
            prev.is_whitespace() || prev == '<'
        };
        if before_ok {
            if let Some(v) = take_value(&text[at + needle.len()..]) {
                return Some(v);
            }
        }
        from = at + needle.len();
        if from >= lower.len() {
            break;
        }
    }
    None
}

/// 解析一份 `.rels` 关系表。
///
/// 刻意不引 XML 解析库：关系表的形态极简单（一堆
/// `<Relationship Id=.. Type=.. Target=../>`），为它多拉一个 XML 依赖不划算。
/// **坏条目跳过、不让整份失败**——探测阶段宁可少认几条，也不要因为一条格式怪
/// 就什么都看不到。
pub fn parse_relationships(xml: &str) -> Vec<Relationship> {
    let mut out = Vec::new();
    // 按 `<Relationship` 切分：每段就是一条（末尾的 `</Relationships>` 那种
    // 不含该前缀，自然被忽略）
    for chunk in xml.split("<Relationship").skip(1) {
        let seg = match chunk.find('>') {
            Some(end) => &chunk[..end],
            None => chunk,
        };
        let (Some(id), Some(rel_type), Some(target)) =
            (attr(seg, "Id"), attr(seg, "Type"), attr(seg, "Target"))
        else {
            continue;
        };
        out.push(Relationship {
            id,
            rel_type,
            target,
        });
    }
    out
}

/// 读出容器里所有关系表的内容（`.rels` 条目），解析成结构化关系。
///
/// 关系表可能不止一份（根 `_rels/.rels` + 各 part 自己的 `_rels/*.rels`），
/// 所以返回 `(来源条目名, 关系列表)`。
pub fn read_relationships(path: &Path) -> Result<Vec<(String, Vec<Relationship>)>> {
    let file = std::fs::File::open(path)
        .map_err(|e| SceneError::Zip(format!("打开 {} 失败：{e}", path.display())))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| SceneError::Zip(e.to_string()))?;

    let names: Vec<String> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| f.name().to_string()))
        .filter(|n| n.to_ascii_lowercase().ends_with(".rels"))
        .collect();

    let mut out = Vec::new();
    for n in names {
        if let Ok(text) = read_entry(path, &n, 1024 * 1024) {
            out.push((n, parse_relationships(&text)));
        }
    }
    Ok(out)
}

/// 把课件里的**图片资源**解出来写到 `out_dir`，返回 `(文件数, 总字节)`。
///
/// 用途很直接：老师手上的课件里那堆素材，至少能拿出来用。
///
/// 只取图片是有意的——内容 XML 的 schema 还没吃透，解出来也读不懂；而图片是
/// 自解释的，解开就能看。**路径做了防穿越**（条目名不许带 `..` 或绝对路径），
/// 因为 ZIP 条目名来自文件本身，不能当可信输入。
pub fn extract_assets(path: &Path, out_dir: &Path) -> Result<(usize, u64)> {
    let file = std::fs::File::open(path)
        .map_err(|e| SceneError::Zip(format!("打开 {} 失败：{e}", path.display())))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| SceneError::Zip(e.to_string()))?;

    // 先挑出要解哪些，避免边遍历边建目录
    let targets: Vec<(usize, String)> = (0..zip.len())
        .filter_map(|i| zip.by_index(i).ok().map(|f| (i, f.name().to_string())))
        .filter(|(_, n)| classify(n) == EntryKind::Image && safe_entry_name(n))
        .collect();

    std::fs::create_dir_all(out_dir)
        .map_err(|e| SceneError::Zip(format!("创建 {} 失败：{e}", out_dir.display())))?;

    let mut count = 0usize;
    let mut bytes = 0u64;
    for (idx, name) in targets {
        let mut f = zip
            .by_index(idx)
            .map_err(|e| SceneError::Zip(e.to_string()))?;
        // 拍平目录层级，只留文件名——顺带彻底避开路径拼接问题
        let flat = name
            .rsplit('/')
            .next()
            .unwrap_or("asset")
            .replace('\\', "_");
        let dest = out_dir.join(format!("{count:04}_{flat}"));
        let mut buf = Vec::new();
        if f.read_to_end(&mut buf).is_err() {
            continue;
        }
        if std::fs::write(&dest, &buf).is_ok() {
            count += 1;
            bytes += buf.len() as u64;
        }
    }
    Ok((count, bytes))
}

/// 条目名是否安全（不含路径穿越、不是绝对路径）。
fn safe_entry_name(name: &str) -> bool {
    if name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    // 盘符形式 `C:` 也拒掉
    if name.len() >= 2 && name.as_bytes()[1] == b':' {
        return false;
    }
    !name.split(['/', '\\']).any(|seg| seg == ".." || seg == ".")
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
    fn extract_assets_writes_images_flat() {
        let p = tmp("extract");
        make_opc(&p, true);
        let out = std::env::temp_dir().join(format!("rn_enbx_out_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        let (n, bytes) = extract_assets(&p, &out).unwrap();
        assert_eq!(n, 1, "样本里只有一张图片");
        assert!(bytes > 0);
        let files: Vec<_> = std::fs::read_dir(&out)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(files.len(), 1);
        assert!(
            files[0].ends_with("thumb.png"),
            "目录层级应被拍平，实际 {files:?}"
        );
        let _ = std::fs::remove_dir_all(&out);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn safe_entry_name_blocks_traversal() {
        assert!(safe_entry_name("assets/thumb.png"));
        assert!(!safe_entry_name("../evil.png"));
        assert!(!safe_entry_name("a/../../evil.png"));
        assert!(!safe_entry_name("/etc/passwd"));
        assert!(!safe_entry_name("C:/windows/x.png"));
    }

    #[test]
    fn parse_relationships_reads_opc_entries() {
        let xml = r#"<?xml version="1.0"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://x/relationships/metadata" Target="SaveInfoMetadataFile.xml"/>
  <Relationship Id="rId2" Type="http://x/relationships/thumbnail" Target="assets/thumb.png"/>
</Relationships>"#;
        let rels = parse_relationships(xml);
        assert_eq!(rels.len(), 2, "应解析出两条关系");
        assert_eq!(rels[0].id, "rId1");
        assert_eq!(rels[0].target, "SaveInfoMetadataFile.xml");
        assert_eq!(rels[0].short_type(), "metadata");
        assert_eq!(rels[1].short_type(), "thumbnail");
    }

    #[test]
    fn parse_relationships_skips_broken_entries() {
        let xml = r#"<Relationships>
<Relationship Id="a" Type="t/x" Target="ok.xml"/>
<Relationship Type="t/y" Target="no-id.xml"/>
<Relationship Id="c" Target="no-type.xml"/>
</Relationships>"#;
        let rels = parse_relationships(xml);
        assert_eq!(rels.len(), 1, "缺必需属性的条目该跳过，不该让整份失败");
        assert_eq!(rels[0].id, "a");
    }

    #[test]
    fn attr_requires_the_name_to_start_a_token() {
        // `Target` 不能命中 `SomeTarget` 的尾巴——这是「先定位属性名」的意义所在
        let seg = r#" SomeTarget="wrong" Target="right""#;
        assert_eq!(attr(seg, "Target").as_deref(), Some("right"));
        assert_eq!(attr(seg, "Missing"), None);
    }

    #[test]
    fn read_relationships_walks_the_container() {
        let p = tmp("rels");
        make_opc(&p, true);
        let all = read_relationships(&p).unwrap();
        assert_eq!(all.len(), 1, "样本里只有根关系表");
        assert_eq!(all[0].0, "_rels/.rels");
        let _ = std::fs::remove_file(&p);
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
