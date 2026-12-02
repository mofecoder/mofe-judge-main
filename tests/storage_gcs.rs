//! GCS クライアントとテストケースのキャッシュ（MOFE_TEST_GCS_ENDPOINT が無ければ飛ばす）。

mod common;

use mofe_judge_worker::config::GcsConfig;
use mofe_judge_worker::storage::{Cache, Gcs, GcsError, OutputStore, StorageError, sync_testcases};

struct Fake {
    endpoint: String,
    bucket: String,
    http: reqwest::Client,
}

impl Fake {
    async fn new() -> Option<Self> {
        let endpoint = common::env_or_skip("MOFE_TEST_GCS_ENDPOINT")?;
        let bucket = format!("t-{}", ulid::Ulid::generate().to_string().to_lowercase());
        let http = reqwest::Client::new();
        let r = http
            .post(format!("{endpoint}/storage/v1/b"))
            .json(&serde_json::json!({ "name": bucket }))
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success(), "{:?}", r.text().await);
        Some(Self {
            endpoint,
            bucket,
            http,
        })
    }

    async fn put(&self, name: &str, data: &[u8]) {
        let mut url = reqwest::Url::parse(&format!(
            "{}/upload/storage/v1/b/{}/o",
            self.endpoint, self.bucket
        ))
        .unwrap();
        url.query_pairs_mut()
            .append_pair("uploadType", "media")
            .append_pair("name", name);
        let r = self
            .http
            .post(url)
            .body(data.to_vec())
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success(), "{:?}", r.text().await);
    }

    async fn gcs(&self) -> Gcs {
        Gcs::new(&GcsConfig {
            endpoint: self.endpoint.clone(),
            ..Default::default()
        })
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn list_and_get() {
    let Some(f) = Fake::new().await else { return };
    f.put("p/input/a b.txt", b"1 2\n").await;
    f.put("p/input/c.txt", b"3\n").await;
    f.put("q/input/x.txt", b"x").await;
    let gcs = f.gcs().await;

    let mut objs = gcs.list(&f.bucket, "p/input/").await.unwrap();
    objs.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<_> = objs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["p/input/a b.txt", "p/input/c.txt"]);
    assert_eq!(objs[0].size, 4);
    assert!(objs[0].generation > 0);

    let body = gcs
        .get(&f.bucket, "p/input/a b.txt", Some(objs[0].generation))
        .await
        .unwrap();
    assert_eq!(&body[..], b"1 2\n");
    assert!(matches!(
        gcs.get(&f.bucket, "p/input/none", None).await,
        Err(GcsError::NotFound(_))
    ));
    assert!(gcs.list(&f.bucket, "none/").await.unwrap().is_empty());
}

#[tokio::test]
async fn sync_fetches_only_changed_generations() {
    let Some(f) = Fake::new().await else { return };
    for name in ["01.txt", "02.txt"] {
        f.put(&format!("u1/input/{name}"), format!("in {name}").as_bytes())
            .await;
        f.put(
            &format!("u1/output/{name}"),
            format!("out {name}").as_bytes(),
        )
        .await;
    }
    let gcs = f.gcs().await;
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), "/cache");
    let names = vec!["01.txt".to_string(), "02.txt".to_string()];

    let files = sync_testcases(&gcs, &cache, &f.bucket, "u1", &names)
        .await
        .unwrap();
    assert_eq!(gcs.download_count(), 4);
    assert_eq!(files[0].name, "01.txt");
    assert!(files[0].input.starts_with("/cache/tc/u1/"));
    let local = |p: &std::path::Path| tmp.path().join(p.strip_prefix("/cache").unwrap());
    assert_eq!(
        std::fs::read(local(&files[1].output)).unwrap(),
        b"out 02.txt"
    );

    // 変わっていなければ取得しない。
    let again = sync_testcases(&gcs, &cache, &f.bucket, "u1", &names)
        .await
        .unwrap();
    assert_eq!(again, files);
    assert_eq!(gcs.download_count(), 4);

    // 上書き（generation が変わる）したものだけ取り直す。古い generation はジャッジ中の別の slot が
    // 使っているかもしれないので残し、evict（ジャッジが無いとき）で消す。
    f.put("u1/input/01.txt", b"new").await;
    let updated = sync_testcases(&gcs, &cache, &f.bucket, "u1", &names)
        .await
        .unwrap();
    assert_eq!(gcs.download_count(), 5);
    assert_ne!(updated[0].input, files[0].input);
    assert_eq!(updated[0].output, files[0].output);
    assert_eq!(std::fs::read(local(&updated[0].input)).unwrap(), b"new");
    assert!(local(&files[0].input).exists());
    assert_eq!(
        std::fs::read_dir(tmp.path().join("tc/u1")).unwrap().count(),
        5
    );
    cache.evict(u64::MAX).unwrap();
    assert!(!local(&files[0].input).exists());
    assert_eq!(
        std::fs::read_dir(tmp.path().join("tc/u1")).unwrap().count(),
        4
    );

    // GCS に無い名前はエラー。
    let missing = sync_testcases(&gcs, &cache, &f.bucket, "u1", &["03.txt".to_string()]).await;
    assert!(matches!(missing, Err(StorageError::MissingTestcase(_))));
    let bad = sync_testcases(&gcs, &cache, &f.bucket, "u1", &["../x".to_string()]).await;
    assert!(matches!(bad, Err(StorageError::BadName(_))));
}

#[tokio::test]
async fn concurrent_sync_downloads_once() {
    let Some(f) = Fake::new().await else { return };
    f.put("u2/input/a", b"a").await;
    f.put("u2/output/a", b"A").await;
    let gcs = f.gcs().await;
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), "/cache");
    let names = vec!["a".to_string()];
    let (x, y) = tokio::join!(
        sync_testcases(&gcs, &cache, &f.bucket, "u2", &names),
        sync_testcases(&gcs, &cache, &f.bucket, "u2", &names),
    );
    assert_eq!(x.unwrap(), y.unwrap());
    assert_eq!(gcs.download_count(), 2);
}

/// 出力の保存: 書いたものを読み戻せる。出力のバケットが空なら保存先を作らない。
#[tokio::test]
async fn output_store_uploads() {
    let none = OutputStore::new(&GcsConfig::default()).await.unwrap();
    assert!(none.is_none());

    let Some(f) = Fake::new().await else { return };
    let store = OutputStore::new(&GcsConfig {
        endpoint: f.endpoint.clone(),
        output_bucket: f.bucket.clone(),
        ..Default::default()
    })
    .await
    .unwrap()
    .expect("保存先がある");
    let name = "12/01JTOKEN/34/user_stdout";
    store.put(name, b"c\xffd".to_vec().into()).await.unwrap();
    // 同じ名前は置き換える。
    store.put(name, b"c\xffd\n".to_vec().into()).await.unwrap();
    let body = f.gcs().await.get(&f.bucket, name, None).await.unwrap();
    assert_eq!(&body[..], b"c\xffd\n");
}
