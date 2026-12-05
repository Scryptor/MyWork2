//! Сквозной HTTP-сценарий доски поручений.
#![allow(clippy::unwrap_used)]
mod common;

use axum::http::Method;
use common::{Listen, apis};
use mw_domain::permission::Permission;
use serde_json::json;

const BOARD: &str = "/api/v1/assignments";

#[tokio::test]
async fn shared_assignment_is_one_card_and_progress_is_shared() {
    for t in apis(Listen::Loopback).await {
        let owner = t.admin_token().await;
        let employee = t
            .create_user_with("anna", &[Permission::AssignmentsUse])
            .await;
        let assistant = t
            .create_user_with("ilya", &[Permission::AssignmentsUse])
            .await;
        let anna = t.login("anna").await;
        let ilya = t.login("ilya").await;
        let created = t
            .send(
                Method::POST,
                BOARD,
                Some(&owner),
                Some(json!({
                    "title":"Передать возвраты", "assignee_ids":[employee.id, assistant.id],
                    "steps":["Собрать коробки","Передать курьеру"], "urgent":true
                })),
            )
            .await;
        assert_eq!(created.status, 201, "{}: {}", t.label, created.body);
        let id = created.body["id"].as_i64().unwrap();
        let card = format!("{BOARD}/{id}");
        let updated = t
            .send(
                Method::PUT,
                &format!("{card}/steps/0"),
                Some(&anna),
                Some(json!({"done": true})),
            )
            .await;
        assert_eq!(updated.status, 200, "{}: {}", t.label, updated.body);
        let mine = t
            .send(
                Method::GET,
                &format!("{BOARD}?scope=mine&urgent=true"),
                Some(&ilya),
                None,
            )
            .await;
        assert_eq!(mine.body["total"], 1, "{}: {}", t.label, mine.body);
        assert_eq!(mine.body["items"][0]["id"], id);
        let detail = t.send(Method::GET, &card, Some(&ilya), None).await;
        assert_eq!(detail.body["steps"][0]["done"], true);
        let people = t
            .send(
                Method::GET,
                &format!("{BOARD}/employees"),
                Some(&anna),
                None,
            )
            .await;
        assert!(
            people
                .body
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["id"] == assistant.id)
        );
        let done = t
            .send(
                Method::PUT,
                &format!("{card}/steps/1"),
                Some(&ilya),
                Some(json!({"done":true})),
            )
            .await;
        assert_eq!(done.status, 200, "{}", done.body);
        assert_eq!(done.body["done"], true);
        let shared = t
            .send(
                Method::POST,
                BOARD,
                Some(&owner),
                Some(json!({
                    "title": "Проверить почту", "whole_team": true
                })),
            )
            .await;
        assert_eq!(shared.status, 201, "{}", shared.body);
        let shared_id = shared.body["id"].as_i64().unwrap();
        let closed = t
            .send(
                Method::PUT,
                &format!("{BOARD}/{shared_id}/completion"),
                Some(&ilya),
                Some(json!({"done":true})),
            )
            .await;
        assert_eq!(closed.status, 200, "{}", closed.body);
        assert_eq!(closed.body["done"], true);
        let notice = format!("{BOARD}/announcement");
        let empty = t.send(Method::GET, &notice, Some(&owner), None).await;
        let pinned = t
            .send(
                Method::PUT,
                &notice,
                Some(&owner),
                Some(json!({"text":"Сегодня приезжает курьер", "version":empty.body["version"]})),
            )
            .await;
        assert_eq!(pinned.status, 200, "{}", pinned.body);
        let shared = t.send(Method::GET, &notice, Some(&anna), None).await;
        assert_eq!(shared.body["text"], "Сегодня приезжает курьер");
    }
}
