use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Barrier, Mutex, mpsc},
    time::Duration,
};

use flate2::{Compression, write::DeflateEncoder};
use serde_json::{Value, json};
use tempfile::tempdir;

use super::*;
use super::{
    linkfs::{LinkFileSystem, PathContents},
    metadata::{
        MetadataSectionType,
        pack::{InclusiveRange, PackFormat, PackMetadataSection},
    },
    repository::{
        FolderRepositorySource, KnownPack, Pack, PackCompatibility, PackDetector, PackRepository,
        PackSource, Position, RepositorySource,
    },
    resources::{
        CloseableResourceManager, FallbackResourceManager, FilterPattern, MultiPackResourceManager,
        PreparableReloadListener, Prepared, ProfiledReloadInstance, ReloadInstance,
        ResourceFilterSection, ResourceManager, ResourceMetadata, ResourceProvider, SharedState,
        SimpleReloadInstance, StateKey, inline_executor, thread_executor,
    },
};

const DATA: PackType = PackType::ServerData;
const STRING_SECTION: MetadataSectionType<String> = MetadataSectionType::new("test", |value| {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| invalid("expected test string"))
});

fn location(id: &str) -> PackLocationInfo {
    PackLocationInfo {
        id: id.into(),
        title: json!(id),
        source: PackSource::Default,
        known_pack_info: None,
    }
}
fn id(path: &str) -> ResourceId {
    path.parse().unwrap()
}
fn write(root: &Path, path: &str, data: impl AsRef<[u8]>) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, data).unwrap();
}
fn metadata(description: &str) -> Value {
    json!({"pack": {"description": description, "min_format": 121, "max_format": [121]}})
}
fn text(mut reader: impl Read) -> String {
    let mut text = String::new();
    reader.read_to_string(&mut text).unwrap();
    text
}
fn pack(root: impl Into<PathBuf>, name: &str) -> PackHandle {
    Arc::new(PathPackResources::new(location(name), root.into()))
}

#[test]
fn pack_formats_compare_major_then_minor_and_decode_legacy_ranges() {
    let version = PackType::ClientResources.format();
    assert_eq!(version, PackFormat::new(97, 1));
    assert_eq!(DATA.format(), PackFormat::new(121, 0));
    let compatible =
        InclusiveRange::new(PackFormat::new(97, 0), PackFormat::new(97, i32::MAX)).unwrap();
    assert_eq!(
        PackCompatibility::for_version(compatible, version),
        PackCompatibility::Compatible
    );
    assert_eq!(
        PackCompatibility::for_version(compatible, PackFormat::new(98, 0)),
        PackCompatibility::TooOld
    );
    assert_eq!(
        PackCompatibility::for_version(compatible, PackFormat::new(96, 999)),
        PackCompatibility::TooNew
    );
    let decode = |value| PackMetadataSection::parse(&value, DATA);
    let legacy = decode(json!({"description":"old","pack_format":18,"supported_formats":{"min_inclusive":17,"max_inclusive":18}})).unwrap();
    assert_eq!(legacy.supported_formats.max, PackFormat::new(18, 0));
    let mixed = decode(
        json!({"description":"cross","pack_format":80,"supported_formats":[80,81],
        "min_format":80,"max_format":[121,3]}),
    )
    .unwrap();
    assert!(mixed.supported_formats.contains(DATA.format()));
    assert!(decode(json!({"description":"missing","pack_format":121})).is_err());
    assert!(decode(json!({"description":"one bound","min_format":121})).is_err());
    assert!(decode(json!({"description":"deprecated","min_format":121,"max_format":121,"supported_formats":121})).is_err());
    assert!(
        decode(json!({"description":"reversed","min_format":[121,4],"max_format":[121,1]}))
            .is_err()
    );
}

#[test]
fn pack_mcmeta_decodes_pack_overlays_filters_and_features() {
    let metadata = ResourceMetadata::from_reader(br#"{
        "pack":{"description":{"text":"Pack"},"min_format":121,"max_format":[121]},
        "overlays":{"entries":[{"directory":"Ignored"}, {"directory":"Old","min_format":120,"max_format":120},
            {"directory":"Current","min_format":[121,0],"max_format":[121,8]}]},
        "features":{"enabled":["vanilla","minecraft:redstone_experiments"]},
        "filter":{"block":[{"namespace":"^minecraft$","path":"^recipes/(test|skip)[0-9]+\\.json$"}]}
    }"#.as_slice()).unwrap();
    let section = PackMetadataSection::SERVER_TYPE
        .read(&metadata)
        .unwrap()
        .unwrap();
    assert_eq!(section.description, json!({"text":"Pack"}));
    assert_eq!(
        section.supported_formats.max,
        PackFormat::new(121, i32::MAX)
    );
    let overlays = OverlayMetadataSection::SERVER_TYPE
        .read(&metadata)
        .unwrap()
        .unwrap();
    assert_eq!(overlays.overlays_for_version(DATA.format()), ["Current"]);
    assert_eq!(
        FeatureFlagsMetadataSection::TYPE
            .read(&metadata)
            .unwrap()
            .unwrap()
            .flags
            .len(),
        2
    );
    let filter = ResourceFilterSection::TYPE
        .read(&metadata)
        .unwrap()
        .unwrap();
    assert!(filter.is_namespace_filtered("minecraft"));
    assert!(!filter.is_namespace_filtered("myminecraft"));
    assert!(filter.is_path_filtered("recipes/skip42.json"));
    assert!(!filter.is_path_filtered("dir/recipes/skip42.json"));
    assert!(
        FilterPattern::new(r"(?:abc){2,4}")
            .unwrap()
            .is_match("xabcabcx")
    );
    assert!(!FilterPattern::new(r"^a{2,3}$").unwrap().is_match("a"));
    let guarded = FilterPattern::new(r"^recipe/(?!keep\b)[a-z]+\.json$").unwrap();
    assert!(guarded.is_match("recipe/remove.json"));
    assert!(!guarded.is_match("recipe/keep.json"));
    let invalid = json!({"entries":[{"directory":"old","formats":80},{"directory":"new","min_format":121,"max_format":121}]});
    assert!(OverlayMetadataSection::parse(&invalid, DATA).is_err());
    assert!(ResourceMetadata::from_reader(b"[]".as_slice()).is_err());
}

#[test]
fn path_pack_reads_valid_files_and_lists_valid_namespaces() {
    let temp = tempdir().unwrap();
    write(temp.path(), PACK_META, metadata("path").to_string());
    write(
        temp.path(),
        "data/example/functions/sub/a.mcfunction",
        "say hello",
    );
    write(temp.path(), "data/example/functions/UPPER", "invalid");
    write(
        temp.path(),
        "data/INVALID/functions/a.mcfunction",
        "invalid",
    );
    write(temp.path(), "data/regular", "invalid");
    let pack = PathPackResources::new(location("path"), temp.path());
    assert_eq!(pack.namespaces(DATA), BTreeSet::from(["example".into()]));
    assert!(!valid_namespace(".."));
    assert!(ResourceId::new("..", PACK_META).is_err());
    let file = id("example:functions/sub/a.mcfunction");
    assert_eq!(
        text(pack.get_resource(DATA, &file).unwrap().get().unwrap()),
        "say hello"
    );
    assert!(pack.get_root_resource(&["..", PACK_META]).is_none());
    assert!(
        pack.get_resource(DATA, &id("example:../pack.mcmeta"))
            .is_none()
    );
    assert_eq!(
        pack.get_metadata_section(PackMetadataSection::SERVER_TYPE)
            .unwrap()
            .unwrap()
            .description,
        "path"
    );
    let mut ids = Vec::new();
    pack.list_resources(DATA, "example", "functions", &mut |id, _| ids.push(id));
    assert_eq!(ids, [file]);
}

fn little16(out: &mut Vec<u8>, n: u16) {
    out.extend(n.to_le_bytes());
}
fn little32(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_le_bytes());
}

fn archive(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut zip = Vec::new();
    let mut directory = Vec::new();
    for &(name, data, deflate) in files {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let compressed = if deflate {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        } else {
            data.to_vec()
        };
        let offset = zip.len() as u32;
        let common_header = |output: &mut Vec<u8>| {
            for n in [20, 0, if deflate { 8 } else { 0 }, 0, 0] {
                little16(output, n);
            }
            for n in [crc.sum(), compressed.len() as u32, data.len() as u32] {
                little32(output, n);
            }
            little16(output, name.len() as u16);
            little16(output, 0);
        };
        little32(&mut zip, 0x04034b50);
        common_header(&mut zip);
        zip.extend(name.as_bytes());
        zip.extend(&compressed);
        little32(&mut directory, 0x02014b50);
        little16(&mut directory, 20);
        common_header(&mut directory);
        for _ in 0..3 {
            little16(&mut directory, 0);
        }
        little32(&mut directory, 0);
        little32(&mut directory, offset);
        directory.extend(name.as_bytes());
    }
    let offset = zip.len() as u32;
    let length = directory.len() as u32;
    zip.extend(directory);
    little32(&mut zip, 0x06054b50);
    for n in [0, 0, files.len() as u16, files.len() as u16] {
        little16(&mut zip, n);
    }
    little32(&mut zip, length);
    little32(&mut zip, offset);
    little16(&mut zip, 0);
    zip
}

#[test]
fn zip_pack_reads_stored_deflated_and_empty_entries() {
    let temp = tempdir().unwrap();
    let bytes = archive(&[
        (PACK_META, metadata("zip").to_string().as_bytes(), false),
        ("data/example/recipes/a.json", b"stored", false),
        ("data/example/recipes/b.json", b"deflated", true),
        ("data/example/recipes/c.json", b"", true),
        ("data/Bad/recipes/a.json", b"ignore", false),
    ]);
    let file = temp.path().join("pack.zip");
    fs::write(&file, &bytes).unwrap();
    let pack = FilePackResources::new(location("zip"), &file).unwrap();
    for (name, expected) in [("a", "stored"), ("b", "deflated"), ("c", "")] {
        let resource = pack
            .get_resource(DATA, &id(&format!("example:recipes/{name}.json")))
            .unwrap();
        assert_eq!(text(resource.get().unwrap()), expected);
    }
    assert_eq!(pack.namespaces(DATA), BTreeSet::from(["example".into()]));
    let mut count = 0;
    pack.list_resources(DATA, "example", "recipes", &mut |_, _| count += 1);
    assert_eq!(count, 3);
    assert_eq!(
        pack.get_metadata_section(PackMetadataSection::SERVER_TYPE)
            .unwrap()
            .unwrap()
            .description,
        "zip"
    );
    let resource = id("example:recipes/a.json");
    let stale = pack.get_resource(DATA, &resource).unwrap();
    pack.close();
    assert!(stale.get().is_err());
    let reopened = pack.get_resource(DATA, &resource).unwrap();
    assert_eq!(text(reopened.get().unwrap()), "stored");
    let mut broken = bytes;
    let offset = broken
        .windows(6)
        .position(|window| window == b"stored")
        .unwrap();
    broken[offset] = b'X';
    let file = temp.path().join("broken.zip");
    fs::write(&file, broken).unwrap();
    let damaged = FilePackResources::new(location("broken"), file).unwrap();
    let supplier = damaged
        .get_resource(DATA, &id("example:recipes/a.json"))
        .unwrap();
    assert_eq!(
        supplier
            .get()
            .unwrap()
            .read_to_end(&mut Vec::new())
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn overlays_apply_last_first_and_keep_primary_metadata() {
    let temp = tempdir().unwrap();
    let primary = temp.path().join("primary");
    let first = temp.path().join("first");
    let last = temp.path().join("last");
    for (dir, contents) in [(&primary, "primary"), (&first, "first"), (&last, "last")] {
        write(dir, PACK_META, metadata(contents).to_string());
        write(dir, "data/test/recipe/x.json", contents);
    }
    write(&first, "data/test/recipe/y.json", "first only");
    write(&last, "data/extra/recipe/z.json", "extra");
    let overlay = OverlayedPackResources::new(
        pack(primary, "primary"),
        vec![pack(first, "first"), pack(last, "last")],
    );
    assert_eq!(
        overlay
            .get_metadata_section(PackMetadataSection::SERVER_TYPE)
            .unwrap()
            .unwrap()
            .description,
        "primary"
    );
    assert_eq!(
        text(
            overlay
                .get_resource(DATA, &id("test:recipe/x.json"))
                .unwrap()
                .get()
                .unwrap()
        ),
        "last"
    );
    let mut files = BTreeMap::new();
    overlay.list_resources(DATA, "test", "recipe", &mut |id, file| {
        files.insert(id, text(file.get().unwrap()));
    });
    assert_eq!(files[&id("test:recipe/x.json")], "last");
    assert_eq!(files[&id("test:recipe/y.json")], "first only");
    assert_eq!(
        overlay.namespaces(DATA),
        BTreeSet::from(["extra".into(), "test".into()])
    );
}

#[test]
fn link_file_system_resolves_virtual_paths_and_packs() {
    let temp = tempdir().unwrap();
    write(temp.path(), "source.file", "linked content");
    let mut builder = LinkFileSystem::builder();
    builder
        .put(
            &["data", "example", "dir", "test.json"],
            temp.path().join("source.file"),
        )
        .unwrap();
    let fs = builder.build("test");
    let root = fs.root_path();
    let relative = fs.get_path("data/example/dir/test.json").unwrap();
    assert!(matches!(relative.contents(), PathContents::Relative));
    let absolute = root.resolve(&relative).unwrap();
    assert!(absolute.exists());
    assert_eq!(root.relativize(&absolute).unwrap(), relative);
    assert_eq!(
        fs.provider().read_dir(&absolute.parent().unwrap()).unwrap(),
        std::slice::from_ref(&absolute)
    );
    assert_eq!(
        text(fs.provider().open(&absolute).unwrap()),
        "linked content"
    );
    assert!(fs.provider().check_access(&absolute, true).is_err());
    assert!(fs.get_path("/data//example").is_err());
    assert!(!fs.get_path("/data/missing").unwrap().exists());
    let linked = PathPackResources::new(location("links"), root);
    assert_eq!(
        text(
            linked
                .get_resource(DATA, &id("example:dir/test.json"))
                .unwrap()
                .get()
                .unwrap()
        ),
        "linked content"
    );
}

#[test]
fn repository_discovers_packs_and_inserts_required_packs_on_pending_reload() {
    let temp = tempdir().unwrap();
    write(
        temp.path(),
        "alpha/pack.mcmeta",
        metadata("alpha").to_string(),
    );
    write(temp.path(), "ignored/data/a/recipe/a.json", "{}");
    write(temp.path(), "malformed/pack.mcmeta", "not JSON");
    write(
        temp.path(),
        "beta.zip",
        archive(&[(PACK_META, metadata("beta").to_string().as_bytes(), true)]),
    );
    write(
        temp.path(),
        "unknown/pack.mcmeta",
        r#"{"pack":{"description":"unknown","pack_format":121}}"#,
    );
    let folder = FolderRepositorySource::new(
        temp.path(),
        DATA,
        PackSource::World,
        PackDetector::default(),
    );
    let prototype = super::path_pack::PathResourcesSupplier(temp.path().join("alpha").into());
    let source: Arc<dyn RepositorySource> = Arc::new(move |output: &mut dyn FnMut(Pack)| {
        for (name, side) in [("bottom", Position::Bottom), ("top", Position::Top)] {
            let cfg = PackSelectionConfig {
                required: true,
                default_position: side,
                fixed_position: true,
            };
            let supplier = Arc::new(super::path_pack::PathResourcesSupplier(prototype.0.clone()));
            output(
                Pack::read_meta_and_create(location(name), supplier, DATA, cfg)
                    .unwrap()
                    .unwrap(),
            );
        }
    });
    let mut repository = PackRepository::new(vec![Arc::new(folder), source]);
    repository.reload(false);
    assert_eq!(
        repository.available_ids().collect::<Vec<_>>(),
        [
            "bottom",
            "file/alpha",
            "file/beta.zip",
            "file/unknown",
            "top"
        ]
    );
    assert_eq!(
        repository.get_pack("file/unknown").unwrap().compatibility(),
        PackCompatibility::Unknown
    );
    assert_eq!(repository.selected_ids().count(), 0);
    repository.set_selected(["file/beta.zip", "absent", "file/alpha"], true);
    assert_eq!(
        repository.selected_ids().collect::<Vec<_>>(),
        ["bottom", "file/beta.zip", "file/alpha", "top"]
    );
    assert_eq!(repository.open_all_selected().unwrap().len(), 4);
    fs::remove_file(temp.path().join("beta.zip")).unwrap();
    repository.reload(true);
    assert_eq!(
        repository.selected_ids().collect::<Vec<_>>(),
        ["bottom", "file/alpha", "top"]
    );
    let mut anchor = vec![repository.get_pack("top").unwrap().clone()];
    let bottom = repository.get_pack("bottom").unwrap().clone();
    assert_eq!(
        Position::Top.insert(&mut anchor, bottom, |pack| pack.selection_config, true),
        1
    );

    let known = KnownPack::vanilla("core");
    let mut bytes = Vec::new();
    known.encode(&mut bytes).unwrap();
    assert_eq!(KnownPack::decode(&mut bytes.as_slice()).unwrap(), known);
}

#[test]
fn multi_pack_manager_filters_resources_and_metadata_independently() {
    let temp = tempdir().unwrap();
    let low = temp.path().join("low");
    let mid = temp.path().join("mid");
    let high = temp.path().join("high");
    let filter = temp.path().join("filter");
    for (file, value) in [
        ("a", "low-a"),
        ("b", "low-b"),
        ("c", "low-c"),
        ("d", "low-d"),
    ] {
        write(&low, &format!("data/example/recipe/{file}.json"), value);
        write(
            &low,
            &format!("data/example/recipe/{file}.json.mcmeta"),
            json!({"test":value}).to_string(),
        );
    }
    write(&mid, "data/example/recipe/d.json", "mid-d");
    write(
        &high,
        "data/example/recipe/b.json.mcmeta",
        r#"{"test":"high-b"}"#,
    );
    write(
        &filter,
        PACK_META,
        json!({"filter":{"block":[
            {"namespace":"^example$","path":r"^recipe/(a\.json|c\.json\.mcmeta)$"}
        ]}})
        .to_string(),
    );
    let manager = MultiPackResourceManager::new(
        DATA,
        vec![
            pack(low, "low"),
            pack(mid, "mid"),
            pack(high, "high"),
            pack(filter, "filter"),
        ],
    );
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|name| id(&format!("example:recipe/{name}.json")));
    assert!(manager.get_resource(&a).is_none());
    assert!(manager.get_resource_stack(&a).is_empty());
    let single = manager.get_resource(&b).unwrap();
    assert_eq!(single.source_pack_id(), "low");
    assert_eq!(
        STRING_SECTION
            .read(&single.metadata().unwrap())
            .unwrap()
            .as_deref(),
        Some("high-b")
    );
    let stack = manager.get_resource_stack(&b);
    assert_eq!(
        STRING_SECTION
            .read(&stack[0].metadata().unwrap())
            .unwrap()
            .as_deref(),
        Some("low-b")
    );
    assert_eq!(
        STRING_SECTION
            .read(&manager.get_resource(&c).unwrap().metadata().unwrap())
            .unwrap(),
        None
    );
    assert_eq!(text(manager.open(&d).unwrap()), "mid-d");
    assert_eq!(
        manager
            .get_resource_stack(&d)
            .iter()
            .map(|r| r.source_pack_id())
            .collect::<Vec<_>>(),
        ["low", "mid"]
    );
    let listed = manager.list_resources("recipe", &|_| true).unwrap();
    assert_eq!(
        listed.keys().cloned().collect::<BTreeSet<_>>(),
        BTreeSet::from([b.clone(), c.clone(), d.clone()])
    );
    assert_eq!(
        STRING_SECTION
            .read(&listed[&b].metadata().unwrap())
            .unwrap()
            .as_deref(),
        Some("high-b")
    );
    let stacks = manager.list_resource_stacks("recipe", &|_| true).unwrap();
    assert_eq!(
        STRING_SECTION
            .read(&stacks[&c][0].metadata().unwrap())
            .unwrap(),
        None
    );
    assert_eq!(stacks[&d].len(), 2);
    assert!(manager.list_resources("recipe/", &|_| true).is_err());
    manager.close();
}

struct TestListener {
    id: usize,
    key: StateKey<usize>,
    prepares: Arc<Barrier>,
    applied: Arc<Mutex<Vec<usize>>>,
}

impl PreparableReloadListener for TestListener {
    fn prepare_shared_state(&self, state: &SharedState) -> io::Result<()> {
        state.set(&self.key, self.id + 1);
        Ok(())
    }
    fn prepare(&self, state: &SharedState) -> io::Result<Prepared> {
        self.prepares.wait();
        Ok(Box::new(*state.get(&self.key).unwrap()))
    }
    fn apply(&self, _state: &SharedState, prepared: Prepared) -> io::Result<()> {
        let value = *prepared.downcast::<usize>().unwrap();
        self.applied.lock().unwrap().push(value);
        Ok(())
    }
}

#[test]
fn simple_reload_prepares_in_parallel_waits_for_initial_then_applies_in_order() {
    let applied = Arc::new(Mutex::new(Vec::new()));
    let prepares = Arc::new(Barrier::new(3));
    let listeners: Vec<Arc<dyn PreparableReloadListener>> = (0..2)
        .map(|id| {
            Arc::new(TestListener {
                id,
                key: StateKey::new(),
                prepares: prepares.clone(),
                applied: applied.clone(),
            }) as Arc<dyn PreparableReloadListener>
        })
        .collect();
    let (ready, initial) = mpsc::sync_channel(1);
    let reload = SimpleReloadInstance::start(
        Arc::new(FallbackResourceManager::new(DATA, "example")),
        listeners,
        thread_executor(),
        inline_executor(),
        Box::new(move || initial.recv().map_err(io::Error::other)),
    )
    .unwrap();
    prepares.wait();
    assert!(!reload.is_done());
    assert!(applied.lock().unwrap().is_empty());
    ready.send(()).unwrap();
    reload.wait().unwrap();
    assert_eq!(*applied.lock().unwrap(), [1, 2]);
    assert!(reload.is_done());
    assert_eq!(reload.actual_progress(), 1.0);
}

#[test]
fn reload_reports_preparation_failure_without_waiting_on_initial() {
    struct Fails;
    impl PreparableReloadListener for Fails {
        fn prepare(&self, _: &SharedState) -> io::Result<Prepared> {
            Err(io::Error::other("prepare failed"))
        }
        fn apply(&self, _: &SharedState, _: Prepared) -> io::Result<()> {
            panic!("must never apply")
        }
    }
    let (_ready, initial) = mpsc::channel::<()>();
    let reload = SimpleReloadInstance::start(
        Arc::new(FallbackResourceManager::new(DATA, "example")),
        vec![Arc::new(Fails)],
        thread_executor(),
        inline_executor(),
        Box::new(move || {
            initial
                .recv_timeout(Duration::from_secs(5))
                .map_err(io::Error::other)
        }),
    )
    .unwrap();
    assert_eq!(reload.wait().unwrap_err().to_string(), "prepare failed");
    assert!(reload.check_exceptions().is_err());

    let profiled = ProfiledReloadInstance::start(
        Arc::new(FallbackResourceManager::new(DATA, "example")),
        vec![],
        inline_executor(),
        inline_executor(),
        Box::new(|| Ok(())),
    )
    .unwrap();
    profiled.wait().unwrap();
    assert!(profiled.timings().listeners.is_empty());
}

#[test]
fn downloader_streams_hashes_and_reuses_cached_file() {
    use super::download::{BatchConfig, DownloadHash, DownloadRequest};
    use std::net::TcpListener;
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = server.local_addr().unwrap();
    let responder = std::thread::spawn(move || {
        let (mut request, _) = server.accept().unwrap();
        request
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut header = Vec::new();
        while !header.ends_with(b"\r\n\r\n") && header.len() < 8192 {
            let mut byte = [0];
            request.read_exact(&mut byte).unwrap();
            header.push(byte[0]);
        }
        request
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc")
            .unwrap();
    });
    let cache = tempdir().unwrap();
    let mut queue = DownloadQueue::new(cache.path()).unwrap();
    let id = [1; 16];
    let hash = "a9993e364706816aba3e25717850c26c9cd0d89d";
    let config = || BatchConfig {
        hash_function: DownloadHash::Sha1,
        max_size: 3,
        headers: BTreeMap::new(),
        proxy: None,
        listener: None,
    };
    let first = queue
        .download_batch(
            config(),
            BTreeMap::from([(
                id,
                DownloadRequest {
                    url: format!("http://{address}/test.zip"),
                    hash: None,
                },
            )]),
        )
        .unwrap()
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    let path = &first.downloaded[&id];
    assert_eq!(path.file_name().unwrap(), hash);
    assert_eq!(fs::read(path).unwrap(), b"abc");
    responder.join().unwrap();
    let cached = queue
        .download_batch(
            config(),
            BTreeMap::from([(
                id,
                DownloadRequest {
                    url: format!("http://{address}/test.zip"),
                    hash: Some(hash.into()),
                },
            )]),
        )
        .unwrap()
        .recv_timeout(Duration::from_secs(10))
        .unwrap();
    assert_eq!(&cached.downloaded[&id], path);
    queue.close().unwrap();
    let log = fs::read_to_string(cache.path().join("log.json")).unwrap();
    assert_eq!(log.lines().count(), 2);
    let entry: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert_eq!(entry["file"]["size"], 3);
    assert!(entry["time"].as_str().unwrap().ends_with('Z'));
}
