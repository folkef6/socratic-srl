//! Prerequisites between concepts: "the parent is a prerequisite of the child". They
//! form a graph without cycles within one subject. In the first version they order
//! suggestions and give Claude context; they don't lock anything (design.md §13).

use rusqlite::{Connection, params};
use serde::Serialize;

use super::Library;
use super::structure::subject_of_concept;
use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Prerequisite {
    pub parent_id: i64,
    pub child_id: i64,
}

impl Library {
    /// Makes `parent_id` a prerequisite of `child_id`. Returns false if it already was.
    /// Refuses a concept as its own prerequisite, concepts of different subjects, and
    /// anything that would make a cycle.
    pub fn add_prerequisite(&mut self, parent_id: i64, child_id: i64) -> Result<bool> {
        if parent_id == child_id {
            return Err(Error::Invalid(
                "a concept can't be its own prerequisite".into(),
            ));
        }
        if subject_of_concept(&self.conn, parent_id)? != subject_of_concept(&self.conn, child_id)? {
            return Err(Error::Invalid(
                "prerequisites must be in the same subject".into(),
            ));
        }
        if depends_on(&self.conn, parent_id, child_id)? {
            return Err(Error::Invalid(
                "that would make a cycle: the prerequisite already builds on this concept".into(),
            ));
        }
        let added = self.conn.execute(
            "INSERT OR IGNORE INTO concept_edges (parent_id, child_id) VALUES (?1, ?2)",
            params![parent_id, child_id],
        )?;
        Ok(added == 1)
    }

    /// Returns false if `parent_id` wasn't a prerequisite of `child_id`.
    pub fn remove_prerequisite(&mut self, parent_id: i64, child_id: i64) -> Result<bool> {
        let removed = self.conn.execute(
            "DELETE FROM concept_edges WHERE parent_id = ?1 AND child_id = ?2",
            params![parent_id, child_id],
        )?;
        Ok(removed == 1)
    }
}

/// Whether `concept` builds on `ancestor`, directly or through other concepts.
fn depends_on(conn: &Connection, concept: i64, ancestor: i64) -> Result<bool> {
    // Walk down from the ancestor. UNION (not UNION ALL) drops concepts already seen,
    // so the walk ends even if the graph were somehow cyclic.
    let found = conn.query_row(
        "WITH RECURSIVE builds_on_ancestor(id) AS (
             SELECT ?1
             UNION
             SELECT e.child_id FROM concept_edges e
             JOIN builds_on_ancestor b ON e.parent_id = b.id
         )
         SELECT EXISTS (SELECT 1 FROM builds_on_ancestor WHERE id = ?2)",
        params![ancestor, concept],
        |row| row.get(0),
    )?;
    Ok(found)
}

/// Every prerequisite between concepts of a subject.
pub(super) fn in_subject(conn: &Connection, subject_id: i64) -> Result<Vec<Prerequisite>> {
    let mut stmt = conn.prepare(
        "SELECT e.parent_id, e.child_id
         FROM concept_edges e
         JOIN concepts c ON c.id = e.child_id
         JOIN areas a ON a.id = c.area_id
         WHERE a.subject_id = ?1
         ORDER BY e.parent_id, e.child_id",
    )?;
    let edges = stmt
        .query_map([subject_id], |row| {
            Ok(Prerequisite {
                parent_id: row.get(0)?,
                child_id: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(edges)
}

#[cfg(test)]
mod tests {
    use super::super::testing::library;
    use super::*;
    use crate::level::Level;

    /// A subject with one area and the named concepts, returning their ids in order.
    fn concepts(library: &mut Library, names: &[&str]) -> Vec<i64> {
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "React", Level::DEFAULT_TARGET)
            .unwrap();
        names
            .iter()
            .map(|name| library.create_concept(area.id, name, "").unwrap().id)
            .collect()
    }

    #[test]
    fn adds_and_removes_prerequisites() {
        let (_dir, mut library) = library();
        let ids = concepts(&mut library, &["Closures", "Hooks"]);

        assert!(library.add_prerequisite(ids[0], ids[1]).unwrap());
        assert!(
            !library.add_prerequisite(ids[0], ids[1]).unwrap(),
            "already there"
        );
        let subject_id = library.subjects().unwrap()[0].id;
        assert_eq!(
            library.subject_map(subject_id).unwrap().prerequisites,
            [Prerequisite {
                parent_id: ids[0],
                child_id: ids[1]
            }]
        );

        assert!(library.remove_prerequisite(ids[0], ids[1]).unwrap());
        assert!(!library.remove_prerequisite(ids[0], ids[1]).unwrap());
    }

    #[test]
    fn refuses_cycles_direct_and_indirect() {
        let (_dir, mut library) = library();
        let ids = concepts(&mut library, &["Scope", "Closures", "Hooks"]);
        library.add_prerequisite(ids[0], ids[1]).unwrap();
        library.add_prerequisite(ids[1], ids[2]).unwrap();

        assert!(matches!(
            library.add_prerequisite(ids[0], ids[0]),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            library.add_prerequisite(ids[1], ids[0]),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            library.add_prerequisite(ids[2], ids[0]),
            Err(Error::Invalid(_))
        ));
        // A shortcut in the same direction is fine.
        assert!(library.add_prerequisite(ids[0], ids[2]).unwrap());
    }

    #[test]
    fn refuses_prerequisites_across_subjects() {
        let (_dir, mut library) = library();
        let frontend = concepts(&mut library, &["Hooks"]);
        let backend = library.create_subject("Backend", "").unwrap();
        let area = library
            .create_area(backend.id, "Databases", Level::DEFAULT_TARGET)
            .unwrap();
        let indexes = library.create_concept(area.id, "Indexes", "").unwrap();

        assert!(matches!(
            library.add_prerequisite(indexes.id, frontend[0]),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            library.add_prerequisite(999, frontend[0]),
            Err(Error::NotFound { .. })
        ));
    }
}
