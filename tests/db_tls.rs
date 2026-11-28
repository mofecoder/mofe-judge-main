//! DB への TLS（S9c）: 本番と同じ `ssl-mode=verify_identity&ssl-ca=...` で、IP の SAN の証明書を検証してつなぐ。
//! 証明書は tools/gen-test-certs.sh が tests/tls/ に作る（SAN は IP:127.0.0.1 と IP:172.30.99.10）。
//! compose.test.yaml の mysql が、その証明書で TLS を有効にしている。
//!
//!   MOFE_TEST_DB_URL=mysql://root:root@127.0.0.1:3307/mofe_test cargo test --test db_tls
mod common;

use std::path::PathBuf;
use std::str::FromStr;

use sqlx::mysql::{MySqlConnectOptions, MySqlSslMode};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Executor, MySqlConnection, Row};

fn tls_file(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/tls")
        .join(name);
    assert!(
        p.exists(),
        "{} が無い（tools/gen-test-certs.sh で作る）",
        p.display()
    );
    p
}

/// `MOFE_TEST_DB_URL` に、本番の URL と同じ形の TLS の指定を足す。
fn tls_url(base: &str, ca: &str) -> String {
    let sep = if base.contains('?') { '&' } else { '?' };
    format!(
        "{base}{sep}ssl-mode=verify_identity&ssl-ca={}",
        tls_file(ca).display()
    )
}

async fn cipher(conn: &mut MySqlConnection) -> String {
    sqlx::query("SHOW SESSION STATUS LIKE 'Ssl_cipher'")
        .fetch_one(&mut *conn)
        .await
        .unwrap()
        .get::<String, _>(1)
}

fn base_url() -> Option<String> {
    let url = common::env_or_skip("MOFE_TEST_DB_URL")?;
    let host = MySqlConnectOptions::from_str(&url)
        .unwrap()
        .get_host()
        .to_owned();
    assert_eq!(
        host, "127.0.0.1",
        "証明書の SAN は IP:127.0.0.1 なので、MOFE_TEST_DB_URL は 127.0.0.1 でつなぐ"
    );
    Some(url)
}

/// ① 正しい CA で、IP（SAN にある 127.0.0.1）につながり、TLS になっている。
#[tokio::test]
async fn verify_identity_with_our_ca_connects_over_tls() {
    let Some(base) = base_url() else { return };
    let options = MySqlConnectOptions::from_str(&tls_url(&base, "ca.pem")).unwrap();
    let mut conn = options.connect().await.expect("verify_identity でつながる");
    let c = cipher(&mut conn).await;
    assert!(!c.is_empty(), "Ssl_cipher が空（平文）");
    eprintln!("Ssl_cipher={c}");
    conn.close().await.unwrap();
}

/// ② 別の CA では、検証に落ちる。
#[tokio::test]
async fn verify_identity_with_other_ca_fails() {
    let Some(base) = base_url() else { return };
    let options = MySqlConnectOptions::from_str(&tls_url(&base, "other-ca.pem")).unwrap();
    let err = options
        .connect()
        .await
        .expect_err("別の CA ではつながらない");
    eprintln!("{err}");
}

/// ③ SAN に無い名前（localhost）では、同じ CA でも落ちる。
#[tokio::test]
async fn verify_identity_with_name_not_in_san_fails() {
    let Some(base) = base_url() else { return };
    let options = MySqlConnectOptions::from_str(&tls_url(&base, "ca.pem"))
        .unwrap()
        .host("localhost");
    let err = options
        .connect()
        .await
        .expect_err("SAN に無い名前ではつながらない");
    eprintln!("{err}");
}

/// ④ REQUIRE SSL のユーザーは、平文（ssl-mode=disabled）ではつながらない。TLS ならつながる。
#[tokio::test]
async fn require_ssl_user_rejects_plaintext() {
    let Some(base) = base_url() else { return };
    let admin = MySqlConnectOptions::from_str(&base).unwrap();
    let user = format!(
        "tls_only_{}",
        &ulid::Ulid::generate().to_string().to_lowercase()[..10]
    );
    let mut root = admin.connect().await.unwrap();
    root.execute(AssertSqlSafe(format!(
        "CREATE USER '{user}'@'%' IDENTIFIED BY 'pw' REQUIRE SSL"
    )))
    .await
    .unwrap();

    let as_user = |o: MySqlConnectOptions| o.username(&user).password("pw").database("");
    // 先に TLS でつなぐ。caching_sha2_password のキャッシュができるので、次の平文の接続は
    // RSA の公開鍵の取得（worker の sqlx には無い）を経ずに認証まで進み、サーバの REQUIRE SSL で断られる。
    let tls = as_user(MySqlConnectOptions::from_str(&tls_url(&base, "ca.pem")).unwrap())
        .connect()
        .await;
    let plain = as_user(admin.clone().ssl_mode(MySqlSslMode::Disabled))
        .connect()
        .await;

    root.execute(AssertSqlSafe(format!("DROP USER '{user}'@'%'")))
        .await
        .unwrap();
    root.close().await.unwrap();

    let mut conn = tls.expect("REQUIRE SSL のユーザーも TLS ならつながる");
    assert!(!cipher(&mut conn).await.is_empty());
    conn.close().await.unwrap();
    let err = plain.expect_err("REQUIRE SSL のユーザーは平文ではつながらない");
    eprintln!("{err}");
    let code = err
        .as_database_error()
        .and_then(|e| e.code())
        .map(|c| c.into_owned());
    // 28000 = Access denied（1045）。サーバが断っている。
    assert_eq!(
        code.as_deref(),
        Some("28000"),
        "サーバに断られていない: {err}"
    );
}
