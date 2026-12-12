//! A store that logged Backup Events before Backups were removed still opens, its log
//! reads, and no Sink resends or skips an Event.

use bowerbird_store::{Migrations, Store, StoreSettings, event_log};

const BEFORE: &[Migrations] = &[Migrations {
    area: "events",
    steps: &[include_str!("../migrations/0001_sink_cursor.sql")],
}];

#[tokio::test]
async fn backup_events_go_and_cursors_on_them_move_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bowerbird.db");
    let old = Store::new(StoreSettings { path: path.clone() }, BEFORE);
    old.call(|c| {
        c.execute_batch(
            r#"INSERT INTO event (id, seq, name, payload) VALUES
                 ('event_00000000000000001', 1, 'backup_failed', '{"name":"backup_failed","reason":"disk"}'),
                 ('event_00000000000000002', 2, 'history_pruned', '{"name":"history_pruned","events":1,"jobs":0}'),
                 ('event_00000000000000003', 3, 'backup_created',
                  '{"name":"backup_created","by":null,"backup":"b","size_bytes":1}'),
                 ('event_00000000000000004', 4, 'schedule_ran', '{"name":"schedule_ran","schedule":"backup"}'),
                 ('event_00000000000000005', 5, 'history_pruned', '{"name":"history_pruned","events":2,"jobs":0}');
               INSERT INTO sink_cursor (sink, event_id) VALUES
                 ('first', 'event_00000000000000001'), ('third', 'event_00000000000000003'), ('fourth', 'event_00000000000000004'), ('fifth', 'event_00000000000000005');"#,
        )?;
        Ok(())
    })
    .await
    .unwrap();
    drop(old);

    let store = Store::new(StoreSettings { path }, &[bowerbird_events::MIGRATIONS]);
    let ids = store
        .call(|c| event_log::after(c, None, 10))
        .await
        .unwrap()
        .into_iter()
        .map(|logged| logged.id.to_string())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["event_00000000000000002", "event_00000000000000005"]);
    let cursors = store
        .call(|c| {
            let mut statement =
                c.prepare("SELECT sink, event_id FROM sink_cursor ORDER BY sink")?;
            let rows = statement.query_map([], |row| {
                Ok(format!(
                    "{}={}",
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?.unwrap_or_default()
                ))
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap();
    assert_eq!(
        cursors,
        [
            "fifth=event_00000000000000005",
            "first=",
            "fourth=event_00000000000000002",
            "third=event_00000000000000002"
        ]
    );
}
