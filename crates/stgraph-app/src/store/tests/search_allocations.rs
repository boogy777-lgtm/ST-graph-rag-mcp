use super::super::*;

#[tokio::test]
async fn advanced_search_deduplicates_ordered_groups_after_filtering_and_before_limit() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("grouped-search.db"), 4)
        .await
        .unwrap();
    let db = owner.handle();
    for (path, entries) in [
        (
            "/w/z.st",
            vec![("a", "Other", 1), ("b", "Other", 1), ("c", "Other", 2)],
        ),
        ("/w/a.st", vec![("z", "ProbeNoVariables", 1)]),
    ] {
        let mut publication = FilePublication {
            file: FileRow {
                path: path.to_owned(),
                hash: path.to_owned(),
                index_version: 1,
                ..FileRow::default()
            },
            pous: entries
                .iter()
                .map(|(id, name, line)| PouRow {
                    id: (*id).to_owned(),
                    name: (*name).to_owned(),
                    pou_type: "PROGRAM".to_owned(),
                    file_path: path.to_owned(),
                    start_line: *line,
                    ..PouRow::default()
                })
                .collect(),
            ..FilePublication::default()
        };
        for (id, _, _) in entries.into_iter().filter(|(id, _, _)| *id != "z") {
            for (index, name) in ["Ignored", "ProbeInput", "ProbeSecond"]
                .into_iter()
                .enumerate()
            {
                publication.variables.push(VariableRow {
                    id: format!("{id}-{index}"),
                    pou_id: id.to_owned(),
                    name: name.to_owned(),
                    direction: "VAR_INPUT".to_owned(),
                    var_type: "BOOL".to_owned(),
                    ..VariableRow::default()
                });
            }
        }
        db.publish_file(publication, CancellationToken::new())
            .await
            .unwrap();
    }
    for (query, regex) in [("Probe", false), ("^Probe", true)] {
        let request = SearchRequest {
            query: query.to_owned(),
            case_sensitive: true,
            use_regex: regex,
            pou_type: Some("PROGRAM".to_owned()),
            limit: 0,
            ..SearchRequest::default()
        };
        let SearchResult::Advanced { rows, total } = db
            .search(request.clone(), CancellationToken::new())
            .await
            .unwrap()
        else {
            panic!("advanced search required")
        };
        assert_eq!(total, 4);
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["z", "a", "b", "c"],
        );
        assert!(rows[0].var_name.is_none());
        assert!(rows[1..].iter().all(|row| {
            row.var_name
                .as_deref()
                .is_some_and(|name| name.starts_with("Probe"))
        }));
        let SearchResult::Advanced {
            rows: limited,
            total: limited_total,
        } = db
            .search(
                SearchRequest {
                    limit: 2,
                    ..request
                },
                CancellationToken::new(),
            )
            .await
            .unwrap()
        else {
            panic!("advanced search required")
        };
        assert_eq!(limited_total, total);
        assert_eq!(limited, rows[..2]);
    }
    owner.shutdown().await.unwrap();
}
