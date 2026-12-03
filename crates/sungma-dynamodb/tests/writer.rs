//! The row writer over the DynamoDB table, on DynamoDB Local. Each test
//! gets a table of its own.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod common;

use sungma_dynamodb::items::DynamoTable;
use sungma_write::testkit::rows::Make;

struct MakeDynamo;

impl Make<DynamoTable> for MakeDynamo {
    async fn make(&self) -> DynamoTable {
        DynamoTable::new(common::table().await)
    }
}

sungma_write::row_writer_tests!(MakeDynamo);
