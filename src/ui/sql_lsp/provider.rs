use super::*;

pub struct SqlLspProvider {
    pub catalog: Arc<RwLock<SqlLspCatalog>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
}

impl SqlLspProvider {
    pub fn new(catalog: Arc<RwLock<SqlLspCatalog>>) -> Self {
        Self {
            catalog,
            in_flight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    fn lookup_with_lazy_tables<T: Send + 'static>(
        &self,
        needs_index: bool,
        candidate_tables: Vec<String>,
        stale: T,
        cx: &App,
        query: impl FnOnce(&SqlLspCatalog) -> T + Send + 'static,
    ) -> Task<Result<T>> {
        let (needs_build, groups, index, missing, adapter, rt, generation) = {
            let cat = self.catalog.read().unwrap_or_else(|e| e.into_inner());
            let needs_build =
                needs_index && !cat.objects.is_empty() && cat.object_names.get().is_none();
            let missing = if !candidate_tables.is_empty()
                && !cat.objects.is_empty()
                && cat.adapter.is_some()
                && cat.rt.is_some()
            {
                if needs_build {
                    // Find without blocking on building index yet; background executor will build it
                    Vec::new()
                } else {
                    cat.missing_tables_for_names(&candidate_tables)
                }
            } else {
                Vec::new()
            };
            (
                needs_build,
                Arc::clone(&cat.objects),
                Arc::clone(&cat.object_names),
                missing,
                cat.adapter.clone(),
                cat.rt.clone(),
                cat.generation,
            )
        };

        if !needs_build && missing.is_empty() {
            let cat = self.catalog.read().unwrap_or_else(|e| e.into_inner());
            return Task::ready(Ok(query(&cat)));
        }

        let catalog = Arc::clone(&self.catalog);
        let in_flight = Arc::clone(&self.in_flight);
        cx.background_executor().spawn(async move {
            if needs_build {
                index.get_or_init(|| SqlLspCatalog::build_object_index(&groups));
            }

            let to_fetch: Vec<(String, String)> = if !missing.is_empty() {
                missing
            } else if !candidate_tables.is_empty() {
                let cat = catalog.read().unwrap_or_else(|e| e.into_inner());
                cat.missing_tables_for_names(&candidate_tables)
            } else {
                Vec::new()
            };

            if !to_fetch.is_empty() {
                if let (Some(adapter), Some(rt)) = (adapter, rt) {
                    let mut claimed = Vec::new();
                    {
                        let mut guard = in_flight.lock().unwrap_or_else(|e| e.into_inner());
                        for (sch, tbl) in to_fetch {
                            let key = format!(
                                "{generation}:{}.{}",
                                sch.to_lowercase(),
                                tbl.to_lowercase()
                            );
                            if guard.insert(key.clone()) {
                                claimed.push((key, sch, tbl));
                            }
                        }
                    }

                    if !claimed.is_empty() {
                        let catalog_bg = Arc::clone(&catalog);
                        let in_flight_bg = Arc::clone(&in_flight);
                        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                        rt.spawn(async move {
                            let mut join_set = tokio::task::JoinSet::new();
                            for (key, sch, tbl) in claimed {
                                let adp = Arc::clone(&adapter);
                                join_set.spawn(async move {
                                    let res = adp.get_table_structure(&sch, &tbl).await;
                                    (key, sch, tbl, res)
                                });
                            }
                            while let Some(joined) = join_set.join_next().await {
                                if let Ok((key, sch, tbl, res)) = joined {
                                    if let Ok(st) = res {
                                        if let Ok(mut cat) = catalog_bg.write() {
                                            if cat.generation == generation {
                                                cat.update_schema_table_columns(
                                                    &sch,
                                                    &tbl,
                                                    st.columns,
                                                );
                                            }
                                        }
                                    }
                                    if let Ok(mut guard) = in_flight_bg.lock() {
                                        guard.remove(&key);
                                    }
                                }
                            }
                            let _ = tx.send(());
                        });

                        // Wait briefly so first completion/hover returns fresh cold-table columns directly
                        // without stalling the editor on slow remote databases.
                        let _ = rt
                            .spawn(async move {
                                let _ = tokio::time::timeout(
                                    std::time::Duration::from_millis(800),
                                    rx,
                                )
                                .await;
                            })
                            .await;
                    }
                }
            }

            let cat = catalog.read().unwrap_or_else(|e| e.into_inner());
            if !needs_build || Arc::ptr_eq(&cat.object_names, &index) {
                Ok(query(&cat))
            } else {
                Ok(stale)
            }
        })
    }
}


impl CompletionProvider for SqlLspProvider {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _trigger: CompletionContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let (qualifier, prefix) = extract_prefix_and_qualifier(text, offset);
        let full_sql = text.to_string();
        let end = full_sql.floor_char_boundary(offset.min(full_sql.len()));
        let should_run = qualifier.is_some()
            || !prefix.is_empty()
            || detect_sql_clause(&full_sql[..end], &prefix) == SqlClauseContext::OnClause;
        if !should_run {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let (aliases, mut candidate_tables) = extract_sql_aliases(&full_sql);
        if let Some(ref qual) = qualifier {
            let resolved = aliases.get(qual).cloned().unwrap_or_else(|| qual.clone());
            if !candidate_tables.contains(&resolved) {
                candidate_tables.push(resolved);
            }
        }
        self.lookup_with_lazy_tables(
            true,
            candidate_tables,
            CompletionResponse::Array(Vec::new()),
            cx,
            move |cat| cat.complete_with_context(qualifier, &prefix, &full_sql, &full_sql[..end]),
        )
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _cx: &mut App) -> bool {
        new_text == "."
            || new_text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !new_text.is_empty()
    }
}


impl HoverProvider for SqlLspProvider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let Some(word) = word_at_offset(text, offset) else {
            return Task::ready(Ok(None));
        };
        let lower = word.to_lowercase();
        let full_sql = text.to_string();
        let (aliases, mut candidate_tables) = extract_sql_aliases(&full_sql);
        let resolved = aliases.get(&lower).cloned().unwrap_or_else(|| lower.clone());
        if !candidate_tables.contains(&resolved) {
            candidate_tables.push(resolved);
        }
        self.lookup_with_lazy_tables(true, candidate_tables, None, cx, move |cat| {
            cat.hover_word(&lower)
        })
    }
}

