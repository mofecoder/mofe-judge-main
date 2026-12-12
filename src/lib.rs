//! MofeJudge のジャッジ worker。go-judge に `/run` を投げてジャッジする。

pub mod config;
pub mod db;
pub mod gojudge;
pub mod judge;
pub mod lang;
pub mod memory;
pub mod notify;
pub mod shadow;
pub mod slot;
pub mod smoke;
pub mod storage;
pub mod text;
pub mod worker;
