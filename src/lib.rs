//! MofeJudge の判定 worker。go-judge に `/run` を投げて判定する。

pub mod config;
pub mod db;
pub mod gojudge;
pub mod judge;
pub mod lang;
pub mod notify;
pub mod shadow;
pub mod slot;
pub mod smoke;
pub mod storage;
pub mod text;
pub mod worker;
