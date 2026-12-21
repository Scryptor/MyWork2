mod common;

use common::{
    actor_with, admin, assert_validation, cores, count_audit, ids, make_client, make_order_for,
};
use mw_core::{ClientPhone, CoreError, MergeClients, OrderFilter, OrderSort, VersionedId};
use mw_domain::permission::Permission;

fn merge(target: &mw_core::Client, sources: &[(i64, i64)]) -> MergeClients {
    MergeClients {
        target_id: target.id,
        target_version: target.version,
        sources: sources
            .iter()
            .map(|&(id, version)| VersionedId { id, version })
            .collect(),
        full_name: target.full_name.clone(),
        address: String::new(),
        note: String::new(),
        source: String::new(),
        blacklisted: false,
        drop_phones: Vec::new(),
    }
}

#[tokio::test]
async fn legacy_merge_requires_an_unambiguous_phone_suffix() -> Result<(), CoreError> {
    for t in cores().await {
        let target = make_client(&t, "Старый", &["12025550143"]).await;
        let other = make_client(&t, "Другой", &["72025550143"]).await;
        let mut m = merge(&target, &[(other.id, other.version)]);
        m.drop_phones.push("2025550143".into());
        assert_validation(
            t.core.merge_clients(&admin(), m.clone()).await,
            &[("phones", "country_required")],
        );
        // Отказ не меняет ни одной карточки. Новый редактор исключает только строку +7.
        m.drop_phones = vec!["+72025550143".into()];
        let merged = t.core.merge_clients(&admin(), m).await?;
        assert_eq!(merged.phones, target.phones);
        let source = make_client(&t, "Третий", &["375290000000"]).await;
        let mut m = merge(&merged, &[(source.id, source.version)]);
        m.drop_phones.push("5290000000".into());
        assert_eq!(
            t.core.merge_clients(&admin(), m).await?.phones,
            target.phones
        );
    }
    Ok(())
}

#[tokio::test]
async fn international_phone_merge_drops_only_one_key() -> Result<(), CoreError> {
    for t in cores().await {
        let target = make_client(&t, "Один", &["82025550143"]).await;
        let local = common::country_phone("2025550143", "none");
        let us = common::country_phone("12025550143", "US");
        let source = t
            .core
            .create_client(
                &admin(),
                mw_core::NewClient {
                    full_name: "Другой".into(),
                    phones: vec![us.clone(), local.clone()],
                    ..Default::default()
                },
            )
            .await?;
        assert!(
            t.core
                .similar_clients(&admin(), target.id)
                .await?
                .is_empty()
        );
        let mut m = merge(&target, &[(source.id, 1)]);
        m.drop_phones.push(us.key());
        let kept = t.core.merge_clients(&admin(), m).await?;
        assert_eq!(kept.phones, [target.phones[0].clone(), local]);
    }
    Ok(())
}

#[tokio::test]
async fn merge_bumps_moved_order_and_device_versions() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let target = make_client(&t, "Клиент", &[]).await;
        let source = make_client(&t, "Клиент повторно", &[]).await;
        let unchanged = make_order_for(&t, target.id).await;
        let moved = make_order_for(&t, source.id).await;
        let deleted = make_order_for(&t, source.id).await;
        c.delete_order(a, deleted.id, deleted.version).await?;
        let deleted = c.get_order(a, deleted.id).await?;
        t.clock.advance(chrono::Duration::minutes(1));
        c.merge_clients(a, merge(&target, &[(source.id, source.version)]))
            .await?;

        let after = c.get_order(a, moved.id).await?;
        assert_eq!(after.client_id, target.id);
        assert_eq!(after.version, moved.version + 1, "{}", t.label);
        assert_eq!(after.updated_at, c.now());
        let (Some(old_device), Some(device)) = (&moved.device, &after.device) else {
            panic!("У перенесённого заказа должна сохраниться привязка устройства");
        };
        assert_eq!(device.device_id, old_device.device_id);
        assert_eq!(device.device_version, old_device.device_version + 1);
        let stale = c
            .update_order(
                a,
                moved.id,
                moved.version,
                mw_core::OrderPatch {
                    work_done: Some("Диагностика".into()),
                    ..Default::default()
                },
            )
            .await;
        assert!(
            matches!(stale, Err(CoreError::Conflict { current_version, .. }) if current_version == after.version)
        );
        let existing = c.get_order(a, unchanged.id).await?;
        assert_eq!(existing.version, unchanged.version);
        assert!(existing.device == unchanged.device);
        let gone = c.get_order(a, deleted.id).await?;
        assert_eq!(gone.client_id, target.id);
        assert_eq!(gone.deleted_at, deleted.deleted_at);
        assert_eq!(gone.version, deleted.version + 1);
    }
    Ok(())
}

#[tokio::test]
async fn merge_moves_orders_merges_phones_and_keeps_snapshots() -> Result<(), CoreError> {
    for t in cores().await {
        let a = t
            .core
            .create_client(
                &admin(),
                mw_core::NewClient {
                    full_name: "Анна Ким".into(),
                    phones: vec![ClientPhone {
                        country: None,
                        phone: "8 911 000-00-01".into(),
                        note: "жена".into(),
                    }],
                    ..Default::default()
                },
            )
            .await?;
        let b = t
            .core
            .create_client(
                &admin(),
                mw_core::NewClient {
                    full_name: "Ким Анна".into(),
                    phones: vec![
                        ClientPhone {
                            country: None,
                            phone: "+7 911 000-00-01".into(),
                            note: "дубль".into(),
                        },
                        ClientPhone {
                            country: None,
                            phone: "8 911 000-00-02".into(),
                            note: "раб".into(),
                        },
                    ],
                    ..Default::default()
                },
            )
            .await?;
        make_order_for(&t, a.id).await;
        make_order_for(&t, b.id).await;
        make_order_for(&t, b.id).await;

        let merged = t
            .core
            .merge_clients(&admin(), merge(&a, &[(b.id, b.version)]))
            .await?;
        assert_eq!(merged.id, a.id);
        assert_eq!(merged.version, a.version + 1);
        assert_eq!(
            merged.phones,
            vec![
                ClientPhone {
                    country: None,
                    phone: "89110000001".into(),
                    note: "жена".into()
                },
                ClientPhone {
                    country: None,
                    phone: "89110000002".into(),
                    note: "раб".into()
                },
            ],
            "{}",
            t.label
        );
        assert!(matches!(
            t.core.get_client(&admin(), b.id).await,
            Err(CoreError::NotFound { .. })
        ));
        let orders = t
            .core
            .list_orders(
                &admin(),
                &OrderFilter {
                    client_id: Some(a.id),
                    ..Default::default()
                },
                OrderSort::default(),
                50,
                0,
            )
            .await?;
        assert_eq!(orders.total, 3, "{}", t.label);
        assert_eq!(count_audit(&t.core, "client.merged").await, 1);
        let log = common::audit_json(&t.core, "client.merged").await;
        assert!(log.contains("Ким Анна"), "{log}");
        assert!(log.contains("89110000002"), "{log}");
        // найденный по телефону источника клиент — цель
        assert_eq!(
            ids(t
                .core
                .find_clients_by_phone(&admin(), "89110000002")
                .await?),
            vec![a.id]
        );
    }
    Ok(())
}

#[tokio::test]
async fn merge_with_a_stale_version_changes_nothing() -> Result<(), CoreError> {
    for t in cores().await {
        let a = make_client(&t, "Анна", &["89110000001"]).await;
        let b = make_client(&t, "Анна", &["89110000002"]).await;
        make_order_for(&t, b.id).await;
        let res = t
            .core
            .merge_clients(&admin(), merge(&a, &[(b.id, b.version - 1)]))
            .await;
        assert!(
            matches!(res, Err(CoreError::Conflict { id, .. }) if id == b.id),
            "{} {res:?}",
            t.label
        );
        let stale_target = MergeClients {
            target_version: a.version + 5,
            ..merge(&a, &[(b.id, b.version)])
        };
        assert!(matches!(
            t.core.merge_clients(&admin(), stale_target).await,
            Err(CoreError::Conflict { id, .. }) if id == a.id
        ));
        assert_eq!(t.core.get_client(&admin(), b.id).await?.version, b.version);
        assert_eq!(t.core.get_client(&admin(), a.id).await?, a);
        assert_eq!(count_audit(&t.core, "client.merged").await, 0);
    }
    Ok(())
}

#[tokio::test]
async fn merge_validates_sources_and_name() -> Result<(), CoreError> {
    for t in cores().await {
        let a = make_client(&t, "Анна", &["89110000001"]).await;
        let b = make_client(&t, "Борис", &[]).await;
        let (bid, bv) = (b.id, b.version);
        assert_validation(
            t.core.merge_clients(&admin(), merge(&a, &[])).await,
            &[("sources", "invalid")],
        );
        assert_validation(
            t.core
                .merge_clients(&admin(), merge(&a, &[(bid, bv), (bid, bv)]))
                .await,
            &[("sources", "invalid")],
        );
        assert_validation(
            t.core
                .merge_clients(&admin(), merge(&a, &[(a.id, a.version)]))
                .await,
            &[("sources", "invalid")],
        );
        // имя пустое и телефонов нет → full_name обязательно
        let c = make_client(&t, "Вера", &[]).await;
        let d = make_client(&t, "Дима", &[]).await;
        let mut m = merge(&c, &[(d.id, d.version)]);
        m.full_name = " ".into();
        assert_validation(
            t.core.merge_clients(&admin(), m).await,
            &[("full_name", "required")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn merge_needs_clients_merge_permission() -> Result<(), CoreError> {
    for t in cores().await {
        let a = make_client(&t, "Анна", &[]).await;
        let b = make_client(&t, "Анна", &[]).await;
        assert!(matches!(
            t.core
                .merge_clients(
                    &actor_with(&[Permission::ClientsEdit]),
                    merge(&a, &[(b.id, b.version)])
                )
                .await,
            Err(CoreError::Forbidden(Permission::ClientsMerge))
        ));
        assert!(t.core.get_client(&admin(), b.id).await.is_ok());
    }
    Ok(())
}

#[tokio::test]
async fn similar_clients_are_at_most_twenty_by_name() -> Result<(), CoreError> {
    for t in cores().await {
        let subject = make_client(&t, "Кот", &["8 900 777-77-77"]).await;
        // Добавлены в обратном порядке имён: порядок ответа — по имени, а не по номеру.
        for i in (1..=25).rev() {
            make_client(&t, &format!("Клиент {i:02}"), &["+7 900 777-77-77"]).await;
        }
        let similar = t.core.similar_clients(&admin(), subject.id).await?;
        let names: Vec<String> = similar.iter().map(|c| c.full_name.clone()).collect();
        let expected: Vec<String> = (1..=20).map(|i| format!("Клиент {i:02}")).collect();
        assert_eq!(names, expected, "{}", t.label);
    }
    Ok(())
}

fn numbers(from: u32, n: u32) -> Vec<String> {
    (from..from + n).map(|i| format!("8911{i:07}")).collect()
}

#[tokio::test]
async fn merge_drops_phones_so_that_twelve_become_ten() -> Result<(), CoreError> {
    for t in cores().await {
        let own = numbers(1, 6);
        let other = numbers(100, 6);
        let a = make_client(
            &t,
            "Анна",
            &own.iter().map(String::as_str).collect::<Vec<_>>(),
        )
        .await;
        let b = make_client(
            &t,
            "Анна",
            &other.iter().map(String::as_str).collect::<Vec<_>>(),
        )
        .await;
        // Без отбрасывания 12 номеров не помещаются: 422, ничего не изменилось.
        assert_validation(
            t.core
                .merge_clients(&admin(), merge(&a, &[(b.id, b.version)]))
                .await,
            &[("phones", "out_of_range")],
        );
        // Ключ пишется иначе (+7…), чем номер (8…): ключ один.
        let m = MergeClients {
            drop_phones: vec![format!("+7{}", &own[0][1..]), other[5].clone()],
            ..merge(&a, &[(b.id, b.version)])
        };
        let kept = t.core.merge_clients(&admin(), m).await?;
        assert_eq!(kept.phones.len(), 10, "{}", t.label);
        let digits: Vec<&str> = kept.phones.iter().map(|p| p.phone.as_str()).collect();
        assert!(!digits.contains(&own[0].as_str()) && !digits.contains(&other[5].as_str()));
        assert_eq!(digits[0], own[1], "порядок остальных сохранён");
    }
    Ok(())
}

#[tokio::test]
async fn a_failed_merge_leaves_every_phone_in_place() -> Result<(), CoreError> {
    for t in cores().await {
        let own = numbers(1, 3);
        let other = numbers(100, 3);
        let a = make_client(
            &t,
            "Анна",
            &own.iter().map(String::as_str).collect::<Vec<_>>(),
        )
        .await;
        let b = make_client(
            &t,
            "Анна",
            &other.iter().map(String::as_str).collect::<Vec<_>>(),
        )
        .await;
        let m = MergeClients {
            drop_phones: vec![own[0].clone(), other[0].clone()],
            ..merge(&a, &[(b.id, b.version - 1)])
        };
        assert!(matches!(
            t.core.merge_clients(&admin(), m).await,
            Err(CoreError::Conflict { id, .. }) if id == b.id
        ));
        assert_eq!(t.core.get_client(&admin(), a.id).await?, a);
        assert_eq!(t.core.get_client(&admin(), b.id).await?, b);
    }
    Ok(())
}

#[tokio::test]
async fn an_unknown_key_in_drop_phones_is_ignored() -> Result<(), CoreError> {
    for t in cores().await {
        let a = make_client(&t, "Анна", &["89110000001"]).await;
        let b = make_client(&t, "Анна", &["89110000002"]).await;
        let m = MergeClients {
            drop_phones: vec!["89990000000".into(), "не номер".into(), String::new()],
            ..merge(&a, &[(b.id, b.version)])
        };
        let kept = t.core.merge_clients(&admin(), m).await?;
        assert_eq!(kept.phones.len(), 2, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn previous_links_point_to_the_surviving_client_after_two_merges() -> Result<(), CoreError> {
    for t in cores().await {
        let a = make_client(&t, "Клиент А", &["101010"]).await;
        let b = make_client(&t, "Клиент Б", &["202020"]).await;
        let c = make_client(&t, "Клиент В", &["303030"]).await;
        let b = t
            .core
            .merge_clients(&admin(), merge(&b, &[(a.id, a.version)]))
            .await?;
        t.core
            .merge_clients(&admin(), merge(&c, &[(b.id, b.version)]))
            .await?;
        assert_eq!(t.core.merged_client(&admin(), a.id).await?.id, c.id);
        assert_eq!(t.core.merged_client(&admin(), b.id).await?.id, c.id);
        assert!(matches!(
            t.core.merged_client(&actor_with(&[]), a.id).await,
            Err(CoreError::Forbidden(_))
        ));
        for id in [c.id, i64::MAX] {
            assert!(matches!(
                t.core.merged_client(&admin(), id).await,
                Err(CoreError::NotFound { .. })
            ));
        }
    }
    Ok(())
}

#[tokio::test]
async fn merge_keeps_both_files_with_the_same_name() -> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().map_err(|e| CoreError::Internal(e.to_string()))?;
        let core = t.core.clone().with_attachments_dir(dir.path().into());
        let target = make_client(&t, "Основной", &[]).await;
        let source = make_client(&t, "Дубликат", &[]).await;
        for (client, value) in [(&target, 1), (&source, 2)] {
            core.add_client_attachment(&admin(), client.id, "плата.brd", vec![value])
                .await?;
        }
        core.merge_clients(&admin(), merge(&target, &[(source.id, source.version)]))
            .await?;
        let files = core.list_client_attachments(&admin(), target.id).await?;
        assert_eq!(files.len(), 2);
        for (file, value) in files.iter().zip([1, 2]) {
            assert_eq!(file.client_id, Some(target.id));
            let original = core
                .attachment_file(&admin(), file.id, mw_core::AttachmentVariant::Full)
                .await?;
            assert_eq!(std::fs::read(original.path).ok(), Some(vec![value]));
        }
        assert!(matches!(
            core.list_client_attachments(&admin(), source.id).await,
            Err(CoreError::NotFound { .. })
        ));
        assert!(matches!(
            core.add_client_attachment(&admin(), source.id, "x", vec![3])
                .await,
            Err(CoreError::NotFound { .. })
        ));
    }
    Ok(())
}

#[tokio::test]
async fn merge_keeps_each_order_in_its_own_subfolder() -> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().map_err(|e| CoreError::Internal(e.to_string()))?;
        let core = t.core.clone().with_attachments_dir(dir.path().into());
        let target = make_client(&t, "Основной", &[]).await;
        let source = make_client(&t, "Дубликат", &[]).await;
        let a = make_order_for(&t, target.id).await;
        let b = make_order_for(&t, source.id).await;
        let before = core.order_folder(&admin(), b.id).await?;
        let mut upload = core.start_order_file(&admin(), b.id, "dump.img").await?;
        upload.write(b"123").await?;
        core.finish_order_file(&admin(), upload).await?;
        core.merge_clients(&admin(), merge(&target, &[(source.id, source.version)]))
            .await?;
        let parent = core
            .order_folder(&admin(), a.id)
            .await?
            .parent()
            .ok_or(CoreError::Internal("нет родителя".into()))?
            .to_owned();
        assert_eq!(
            core.order_folder(&admin(), b.id).await?.parent(),
            Some(parent.as_path())
        );
        assert!(!before.exists());
        assert_eq!(core.order_files(&admin(), b.id).await?.len(), 1);
        assert!(core.order_files(&admin(), a.id).await?.is_empty());
    }
    Ok(())
}
