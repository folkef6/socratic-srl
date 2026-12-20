-- A session rates each concept at most once (design.md §4). The app checks this and
-- explains a refusal; the index is a backstop. Ratings outside a session aren't limited.
CREATE UNIQUE INDEX reviews_once_per_session ON reviews (concept_id, session_id)
    WHERE session_id IS NOT NULL;
-- For counting the day's checks against the daily budget.
CREATE INDEX reviews_by_time ON reviews (created_at);
