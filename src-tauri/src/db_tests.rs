use super::*;

fn mem() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    prepare(&conn).unwrap();
    conn
}

fn mk(conn: &Connection, title: &str, parent: Option<i64>) -> i64 {
    create_note(conn, parent, title, "").unwrap()
}

fn default_col(conn: &Connection) -> (i64, i64) {
    let bid = list_boards(conn).unwrap()[0].id;
    (bid, board_data(conn, bid).unwrap().columns[0].id)
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn settings_upsert_and_missing() {
    let conn = mem();
    assert_eq!(get_setting(&conn, "missing"), None);
    assert_eq!(get_setting(&conn, "seeded"), Some("1".to_string()));
    set_setting(&conn, "k", "v1").unwrap();
    assert_eq!(get_setting(&conn, "k"), Some("v1".to_string()));
    set_setting(&conn, "k", "v2").unwrap();
    assert_eq!(get_setting(&conn, "k"), Some("v2".to_string()));
}

#[test]
fn prepare_is_idempotent_and_seeds_one_default_board() {
    let conn = mem();
    let boards = list_boards(&conn).unwrap();
    assert_eq!(boards.len(), 1);
    assert_eq!(boards[0].name, "我的看板");
    let data = board_data(&conn, boards[0].id).unwrap();
    assert_eq!(
        data.columns
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        vec!["待办", "进行中", "完成"]
    );
    assert_eq!(
        data.columns.iter().map(|c| c.position).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    prepare(&conn).unwrap();
    assert_eq!(list_boards(&conn).unwrap().len(), 1);
}

#[test]
fn ensure_defaults_skips_board_when_notes_exist_even_if_unseeded() {
    let conn = mem();
    conn.execute("DELETE FROM boards", []).unwrap();
    conn.execute("DELETE FROM settings WHERE key='seeded'", [])
        .unwrap();
    mk(&conn, "已有笔记", None);
    ensure_defaults(&conn).unwrap();
    assert!(list_boards(&conn).unwrap().is_empty());
    assert_eq!(get_setting(&conn, "seeded"), Some("1".to_string()));
}

#[test]
fn note_crud_and_links() {
    let conn = mem();
    let id = create_note(&conn, None, "标题", "正文 [x](note:1)").unwrap();
    let note = get_note(&conn, id).unwrap().unwrap();
    assert_eq!(note.title, "标题");
    assert_eq!(note.content, "正文 [x](note:1)");
    assert_eq!(note.parent_id, None);
    assert!(note.updated_at > 0);
    update_note(&conn, id, "新标题", "无链接").unwrap();
    let note = get_note(&conn, id).unwrap().unwrap();
    assert_eq!(note.title, "新标题");
    assert_eq!(note.content, "无链接");
    assert_eq!(count(&conn, "links"), 0);
    rename_note(&conn, id, "仅重命名").unwrap();
    let note = get_note(&conn, id).unwrap().unwrap();
    assert_eq!(note.title, "仅重命名");
    assert_eq!(note.content, "无链接");
    delete_note(&conn, id).unwrap();
    assert!(get_note(&conn, id).unwrap().is_none());
}

#[test]
fn create_note_validates_parent_exists_and_is_active() {
    let conn = mem();
    assert!(create_note(&conn, Some(999), "x", "").is_err());
    let parent = mk(&conn, "父", None);
    let child = create_note(&conn, Some(parent), "子", "").unwrap();
    assert_eq!(
        get_note(&conn, child).unwrap().unwrap().parent_id,
        Some(parent)
    );
    delete_note(&conn, parent).unwrap();
    assert!(create_note(&conn, Some(parent), "x", "").is_err());
}

#[test]
fn move_note_validates_self_missing_trashed_cycle_and_valid_moves() {
    let conn = mem();
    let a = mk(&conn, "A", None);
    let b = mk(&conn, "B", Some(a));
    let c = mk(&conn, "C", Some(b));
    assert!(move_note(&conn, a, Some(a)).is_err());
    assert!(move_note(&conn, a, Some(999)).is_err());
    assert!(move_note(&conn, a, Some(c)).is_err());
    let d = mk(&conn, "D", None);
    move_note(&conn, a, Some(d)).unwrap();
    assert_eq!(get_note(&conn, a).unwrap().unwrap().parent_id, Some(d));
    assert_eq!(get_note(&conn, b).unwrap().unwrap().parent_id, Some(a));
    move_note(&conn, a, None).unwrap();
    assert_eq!(get_note(&conn, a).unwrap().unwrap().parent_id, None);
    delete_note(&conn, d).unwrap();
    assert!(move_note(&conn, a, Some(d)).is_err());
}

#[test]
fn list_tree_includes_board_only_flag_and_excludes_trashed() {
    let conn = mem();
    let (board_id, col) = default_col(&conn);
    let board_note = create_board_note(&conn, col).unwrap();
    let meta = list_tree(&conn)
        .unwrap()
        .into_iter()
        .find(|n| n.id == board_note)
        .unwrap();
    assert!(meta.board_only);
    assert_eq!(meta.title, "新任务");
    delete_note(&conn, board_note).unwrap();
    assert!(list_tree(&conn).unwrap().iter().all(|n| n.id != board_note));
    assert!(board_data(&conn, board_id)
        .unwrap()
        .cards
        .iter()
        .all(|c| c.note_id != board_note));
}

#[test]
fn create_board_note_appends_cards_and_promotes_one_by_one() {
    let conn = mem();
    let (board_id, col) = default_col(&conn);
    let n1 = create_board_note(&conn, col).unwrap();
    let n2 = create_board_note(&conn, col).unwrap();
    let data = board_data(&conn, board_id).unwrap();
    let cards: Vec<_> = data.cards.iter().filter(|c| c.column_id == col).collect();
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0].note_id, n1);
    assert_eq!(cards[1].note_id, n2);
    assert_eq!(cards[0].position, 0);
    assert_eq!(cards[1].position, 1);
    assert_eq!(cards[0].title, "新任务");
    delete_card(&conn, cards[0].id).unwrap();
    let meta1 = list_tree(&conn)
        .unwrap()
        .into_iter()
        .find(|n| n.id == n1)
        .unwrap();
    let meta2 = list_tree(&conn)
        .unwrap()
        .into_iter()
        .find(|n| n.id == n2)
        .unwrap();
    assert!(!meta1.board_only);
    assert!(meta2.board_only);
}

#[test]
fn create_board_note_invalid_column_rolls_back_transaction() {
    let conn = mem();
    let before = count(&conn, "notes");
    assert!(create_board_note(&conn, 999).is_err());
    assert_eq!(count(&conn, "notes"), before);
    assert_eq!(count(&conn, "cards"), 0);
}

#[test]
fn delete_note_sets_trash_root_for_whole_subtree() {
    let conn = mem();
    let a = mk(&conn, "A", None);
    let b = mk(&conn, "B", Some(a));
    let c = mk(&conn, "C", Some(b));
    delete_note(&conn, a).unwrap();
    let trash: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM notes WHERE deleted_at IS NOT NULL AND trash_root=?1",
            params![a],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(trash, 3);
    assert_eq!(
        list_trash(&conn)
            .unwrap()
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>(),
        vec![a]
    );
    let _ = (b, c);
}

#[test]
fn restore_keeps_active_parent_and_detaches_when_parent_still_trashed() {
    let conn = mem();
    let a = mk(&conn, "A", None);
    let b = mk(&conn, "B", Some(a));
    let c = mk(&conn, "C", Some(b));
    delete_note(&conn, c).unwrap();
    delete_note(&conn, b).unwrap();
    delete_note(&conn, a).unwrap();
    restore_note(&conn, b).unwrap();
    assert_eq!(get_note(&conn, b).unwrap().unwrap().parent_id, None);
    assert!(get_note(&conn, c).unwrap().is_none());
    assert!(get_note(&conn, a).unwrap().is_none());
    let trash_ids: Vec<i64> = list_trash(&conn).unwrap().iter().map(|n| n.id).collect();
    assert_eq!(trash_ids.len(), 2);
    assert!(trash_ids.contains(&a) && trash_ids.contains(&c));
}

#[test]
fn delete_forever_removes_outgoing_links_and_keeps_others() {
    let conn = mem();
    let target = mk(&conn, "目标", None);
    let src = mk(&conn, "来源", None);
    update_note(
        &conn,
        src,
        "来源",
        &format!("[目标](note:{target}) [自](note:{src})"),
    )
    .unwrap();
    assert_eq!(count(&conn, "links"), 2);
    delete_forever(&conn, src).unwrap();
    assert_eq!(count(&conn, "links"), 0);
    assert!(get_note(&conn, target).unwrap().is_some());
}

#[test]
fn empty_trash_with_no_trash_and_with_multiple_roots() {
    let conn = mem();
    empty_trash(&conn).unwrap();
    let a = mk(&conn, "A", None);
    let b = mk(&conn, "B", Some(a));
    let c = mk(&conn, "C", None);
    delete_note(&conn, a).unwrap();
    delete_note(&conn, c).unwrap();
    assert_eq!(list_trash(&conn).unwrap().len(), 2);
    empty_trash(&conn).unwrap();
    assert_eq!(list_trash(&conn).unwrap().len(), 0);
    assert!(get_note(&conn, a).unwrap().is_none());
    assert!(get_note(&conn, b).unwrap().is_none());
    assert!(get_note(&conn, c).unwrap().is_none());
}

#[test]
fn search_escapes_like_wildcards_and_is_case_insensitive() {
    let conn = mem();
    let pct = create_note(&conn, None, "百分比", "完成 100% 了").unwrap();
    let under = create_note(&conn, None, "下划线", "a_b").unwrap();
    let slash = create_note(&conn, None, "反斜杠", "a\\b").unwrap();
    create_note(&conn, None, "普通", "没有特殊字符").unwrap();
    assert_eq!(
        search(&conn, "%")
            .unwrap()
            .iter()
            .map(|h| h.id)
            .collect::<Vec<_>>(),
        vec![pct]
    );
    assert_eq!(
        search(&conn, "_")
            .unwrap()
            .iter()
            .map(|h| h.id)
            .collect::<Vec<_>>(),
        vec![under]
    );
    assert_eq!(
        search(&conn, "\\")
            .unwrap()
            .iter()
            .map(|h| h.id)
            .collect::<Vec<_>>(),
        vec![slash]
    );
    let upper = create_note(&conn, None, "Hello World", "CONTENT").unwrap();
    assert_eq!(search(&conn, "hello").unwrap()[0].id, upper);
    delete_note(&conn, upper).unwrap();
    assert!(search(&conn, "hello").unwrap().is_empty());
}

#[test]
fn search_snippet_prefers_match_region_and_limits_results() {
    let conn = mem();
    let deep = format!("{}关键结论{}", "前置".repeat(300), "后置".repeat(300));
    let id = create_note(&conn, None, "长笔记", &deep).unwrap();
    let hit = search(&conn, "关键结论").unwrap();
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].id, id);
    assert!(hit[0].snippet.contains("关键结论"));

    for i in 0..65 {
        create_note(&conn, None, &format!("批量{i}"), "common").unwrap();
    }
    assert_eq!(search(&conn, "common").unwrap().len(), 60);
}

#[test]
fn retrieve_case_insensitive_title_weight_and_limit() {
    let conn = mem();
    let title_hit = create_note(&conn, None, "SQLite", "普通正文").unwrap();
    let body_hit = create_note(&conn, None, "普通标题", "这里提到 sqlite").unwrap();
    let hits = retrieve(&conn, &["sqlite".into()], 6).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id, title_hit);
    assert!(hits.iter().any(|h| h.id == body_hit));

    for i in 0..4 {
        create_note(&conn, None, &format!("额外{i}"), "sqlite 内容").unwrap();
    }
    let limited = retrieve(&conn, &["sqlite".into()], 3).unwrap();
    assert_eq!(limited.len(), 3);
}

#[test]
fn retrieve_skips_empty_terms_deleted_notes_and_handles_empty_terms() {
    let conn = mem();
    let keep = create_note(&conn, None, "Keep", "needle").unwrap();
    let deleted = create_note(&conn, None, "Deleted", "needle").unwrap();
    create_note(&conn, None, "Other", "unrelated").unwrap();
    delete_note(&conn, deleted).unwrap();
    let hits = retrieve(&conn, &["".into(), "needle".into()], 6).unwrap();
    assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), vec![keep]);
    assert!(retrieve(&conn, &[], 6).unwrap().is_empty());
    assert!(retrieve(&conn, &["".into()], 6).unwrap().is_empty());
    assert!(retrieve(&conn, &["none-such-term".into()], 6)
        .unwrap()
        .is_empty());
}

#[test]
fn retrieve_ties_break_by_updated_at_desc() {
    let conn = mem();
    let old = create_note(&conn, None, "Old", "same").unwrap();
    let new = create_note(&conn, None, "New", "same").unwrap();
    conn.execute("UPDATE notes SET updated_at=100 WHERE id=?1", params![old])
        .unwrap();
    conn.execute("UPDATE notes SET updated_at=200 WHERE id=?1", params![new])
        .unwrap();
    let hits = retrieve(&conn, &["same".into()], 6).unwrap();
    assert_eq!(
        hits.iter().map(|h| h.id).collect::<Vec<_>>(),
        vec![new, old]
    );
    assert_eq!(hits[0].updated_at, 200);
}

#[test]
fn backlinks_dedup_update_removes_and_ignores_deleted_sources() {
    let conn = mem();
    let target = mk(&conn, "目标", None);
    let a = mk(&conn, "A", None);
    let b = mk(&conn, "B", None);
    update_note(
        &conn,
        a,
        "A",
        &format!("[1](note:{target}) [2](note:{target})"),
    )
    .unwrap();
    update_note(&conn, b, "B", &format!("[1](note:{target})")).unwrap();
    let bl = backlinks(&conn, target).unwrap();
    assert_eq!(bl.len(), 2);
    assert!(bl.iter().any(|n| n.id == a) && bl.iter().any(|n| n.id == b));
    update_note(&conn, a, "A", "无链接").unwrap();
    let bl = backlinks(&conn, target).unwrap();
    assert_eq!(bl.iter().map(|n| n.id).collect::<Vec<_>>(), vec![b]);
    delete_note(&conn, b).unwrap();
    assert!(backlinks(&conn, target).unwrap().is_empty());
}

#[test]
fn parse_links_edge_cases() {
    assert_eq!(parse_links(""), Vec::<i64>::new());
    assert_eq!(parse_links("no link here"), Vec::<i64>::new());
    assert_eq!(
        parse_links("[a](note:10) [b](note:2) [c](note:abc) [d](note:2)"),
        vec![2, 10]
    );
    assert_eq!(
        parse_links("[x](note:12abc) [y](note:999999999999999999999999)"),
        vec![12]
    );
}

#[test]
fn boards_columns_cards_crud_and_order() {
    let conn = mem();
    let b1 = list_boards(&conn).unwrap()[0].id;
    let b2 = create_board(&conn, "二号").unwrap();
    assert_eq!(
        list_boards(&conn)
            .unwrap()
            .iter()
            .map(|b| b.name.as_str())
            .collect::<Vec<_>>(),
        vec!["我的看板", "二号"]
    );
    rename_board(&conn, b2, "改名").unwrap();
    assert_eq!(list_boards(&conn).unwrap()[1].name, "改名");

    let c = create_column(&conn, b1, "新列").unwrap();
    let data = board_data(&conn, b1).unwrap();
    assert_eq!(
        data.columns
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>(),
        vec!["待办", "进行中", "完成", "新列"]
    );
    assert_eq!(data.columns[3].position, 3);
    rename_column(&conn, c, "列改名").unwrap();
    assert_eq!(board_data(&conn, b1).unwrap().columns[3].name, "列改名");

    let n = create_note(&conn, None, "卡片笔记", "").unwrap();
    let card1 = create_card(&conn, c, n).unwrap();
    let card2 = create_card(&conn, c, n).unwrap();
    update_note(&conn, n, "卡片新标题", "").unwrap();
    let data = board_data(&conn, b1).unwrap();
    let cards: Vec<_> = data.cards.iter().filter(|x| x.column_id == c).collect();
    assert_eq!(
        cards.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![card1, card2]
    );
    assert_eq!(cards[0].position, 0);
    assert_eq!(cards[1].position, 1);
    assert_eq!(cards[0].title, "卡片新标题");

    delete_column(&conn, c).unwrap();
    assert!(board_data(&conn, b1)
        .unwrap()
        .columns
        .iter()
        .all(|x| x.id != c));
    assert!(board_data(&conn, b1)
        .unwrap()
        .cards
        .iter()
        .all(|x| x.column_id != c));
}

#[test]
fn deleting_board_promotes_orphan_board_notes() {
    let conn = mem();
    let (board_id, col) = default_col(&conn);
    let note = create_board_note(&conn, col).unwrap();
    delete_board(&conn, board_id).unwrap();
    let meta = list_tree(&conn)
        .unwrap()
        .into_iter()
        .find(|n| n.id == note)
        .unwrap();
    assert!(!meta.board_only);
    assert_eq!(count(&conn, "columns"), 0);
    assert_eq!(count(&conn, "cards"), 0);
}

#[test]
fn empty_trash_purges_cards_referencing_trashed_notes() {
    let conn = mem();
    let (_, col) = default_col(&conn);
    let note = create_note(&conn, None, "n", "").unwrap();
    create_card(&conn, col, note).unwrap();
    delete_note(&conn, note).unwrap();
    assert_eq!(count(&conn, "cards"), 1);
    empty_trash(&conn).unwrap();
    assert_eq!(count(&conn, "cards"), 0);
}

#[test]
fn open_file_persists_data_and_applies_pragmas_on_reopen() {
    let path = std::env::temp_dir().join(format!(
        "notable_test_{}_{}.db",
        std::process::id(),
        now_ms()
    ));
    let id;
    {
        let conn = open(&path).unwrap();
        id = mk(&conn, "持久化", None);
    }
    {
        let conn = open(&path).unwrap();
        assert_eq!(get_note(&conn, id).unwrap().unwrap().title, "持久化");
        assert_eq!(list_boards(&conn).unwrap().len(), 1);
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);
    }
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{}", path.to_string_lossy(), suffix));
    }
}

#[test]
fn move_card_handles_unknown_before_and_cross_column_positions() {
    let conn = mem();
    let (board_id, col1) = default_col(&conn);
    let col2 = board_data(&conn, board_id).unwrap().columns[1].id;
    let n = create_note(&conn, None, "n", "").unwrap();
    let c1 = create_card(&conn, col1, n).unwrap();
    let c2 = create_card(&conn, col1, n).unwrap();
    let c3 = create_card(&conn, col1, n).unwrap();
    // unknown before id appends to the end
    move_card(&conn, c1, col1, Some(999)).unwrap();
    let ids = |conn: &Connection, col: i64| -> Vec<i64> {
        board_data(conn, board_id)
            .unwrap()
            .cards
            .into_iter()
            .filter(|c| c.column_id == col)
            .map(|c| c.id)
            .collect()
    };
    assert_eq!(ids(&conn, col1), vec![c2, c3, c1]);
    // move to front of another column, then move another card into the middle
    move_card(&conn, c1, col2, None).unwrap();
    assert_eq!(ids(&conn, col1), vec![c2, c3]);
    assert_eq!(ids(&conn, col2), vec![c1]);
    move_card(&conn, c3, col2, Some(c1)).unwrap();
    assert_eq!(ids(&conn, col1), vec![c2]);
    assert_eq!(ids(&conn, col2), vec![c3, c1]);
    // moving onto itself falls back to append
    move_card(&conn, c2, col1, Some(c2)).unwrap();
    assert_eq!(ids(&conn, col1), vec![c2]);
}
