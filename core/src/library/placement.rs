//! A structure for a subject, proposed by the tutor in a placement session and edited
//! by the learner before it is saved (design.md §8, §9): areas, their concepts, and
//! prerequisites by name.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use super::Library;
use crate::error::{Error, Result};
use crate::level::Level;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Structure {
    pub areas: Vec<ProposedArea>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedArea {
    pub name: String,
    #[serde(default)]
    pub concepts: Vec<ProposedConcept>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedConcept {
    pub name: String,
    #[serde(default)]
    pub scope: String,
    /// Names of concepts this one builds on: in the proposal, or already in the subject.
    #[serde(default)]
    pub prerequisites: Vec<String>,
}

/// What applying a structure did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedStructure {
    /// Every concept the structure names, new or existing, in its order.
    pub concept_ids: Vec<i64>,
    pub new_areas: usize,
    pub new_concepts: usize,
}

impl Library {
    /// Checks a structure against a subject without changing anything: names present
    /// and unique, prerequisites that exist, and no cycles with the subject's own.
    pub fn check_structure(&self, subject_id: i64, structure: &Structure) -> Result<()> {
        let existing = Existing::load(self, subject_id)?;
        check(structure, &existing)
    }

    /// Adds what a structure has and the subject lacks. Areas and concepts that already
    /// exist are matched by name and left where they are; existing prerequisites stay.
    /// The structure is checked first, so a refused structure changes nothing.
    pub fn apply_structure(
        &mut self,
        subject_id: i64,
        structure: &Structure,
    ) -> Result<AppliedStructure> {
        let existing = Existing::load(self, subject_id)?;
        check(structure, &existing)?;

        let mut areas = existing.areas;
        let mut concepts = existing.concepts;
        let (mut new_areas, mut new_concepts) = (0, 0);
        let mut concept_ids = Vec::new();
        for proposed_area in &structure.areas {
            let area_name = proposed_area.name.trim();
            let area_id = match areas.get(area_name) {
                Some(&id) => id,
                None => {
                    let id = self
                        .create_area(subject_id, area_name, Level::DEFAULT_TARGET)?
                        .id;
                    areas.insert(area_name.to_owned(), id);
                    new_areas += 1;
                    id
                }
            };
            for proposed in &proposed_area.concepts {
                let name = proposed.name.trim();
                let id = match concepts.get(name) {
                    Some(&id) => id,
                    None => {
                        let id = self.create_concept(area_id, name, &proposed.scope)?.id;
                        concepts.insert(name.to_owned(), id);
                        new_concepts += 1;
                        id
                    }
                };
                concept_ids.push(id);
            }
        }
        for (child, parent) in proposed_edges(structure) {
            self.add_prerequisite(concepts[parent], concepts[child])?;
        }
        Ok(AppliedStructure {
            concept_ids,
            new_areas,
            new_concepts,
        })
    }
}

/// The subject's areas and concepts by name, and its prerequisites by concept name.
struct Existing {
    areas: HashMap<String, i64>,
    concepts: HashMap<String, i64>,
    edges: Vec<(String, String)>,
}

impl Existing {
    fn load(library: &Library, subject_id: i64) -> Result<Existing> {
        let map = library.subject_map(subject_id)?;
        let names: HashMap<i64, String> = map
            .areas
            .iter()
            .flat_map(|area| &area.concepts)
            .map(|concept| (concept.id, concept.name.clone()))
            .collect();
        Ok(Existing {
            areas: map
                .areas
                .iter()
                .map(|a| (a.area.name.clone(), a.area.id))
                .collect(),
            concepts: names.iter().map(|(id, name)| (name.clone(), *id)).collect(),
            edges: map
                .prerequisites
                .iter()
                .map(|edge| {
                    (
                        names[&edge.parent_id].clone(),
                        names[&edge.child_id].clone(),
                    )
                })
                .collect(),
        })
    }
}

/// (child, parent) for each proposed prerequisite, trimmed.
fn proposed_edges(structure: &Structure) -> impl Iterator<Item = (&str, &str)> {
    structure
        .areas
        .iter()
        .flat_map(|area| &area.concepts)
        .flat_map(|concept| {
            concept
                .prerequisites
                .iter()
                .map(move |parent| (concept.name.trim(), parent.trim()))
        })
}

fn check(structure: &Structure, existing: &Existing) -> Result<()> {
    let invalid = |message: String| Err(Error::Invalid(message));

    let mut area_names = BTreeSet::new();
    let mut concept_names = BTreeSet::new();
    for area in &structure.areas {
        let name = area.name.trim();
        if name.is_empty() {
            return invalid("every area needs a name".into());
        }
        if !area_names.insert(name) {
            return invalid(format!("the area \"{name}\" appears twice"));
        }
        for concept in &area.concepts {
            let name = concept.name.trim();
            if name.is_empty() {
                return invalid(format!(
                    "every concept in \"{}\" needs a name",
                    area.name.trim()
                ));
            }
            if !concept_names.insert(name) {
                return invalid(format!("the concept \"{name}\" appears twice"));
            }
        }
    }
    if concept_names.is_empty() {
        return invalid("the structure has no concepts".into());
    }

    for (child, parent) in proposed_edges(structure) {
        if child == parent {
            return invalid(format!("\"{child}\" can't be its own prerequisite"));
        }
        if !concept_names.contains(parent) && !existing.concepts.contains_key(parent) {
            return invalid(format!(
                "\"{child}\" builds on \"{parent}\", which is neither in the structure nor in the subject"
            ));
        }
    }

    let edges = existing
        .edges
        .iter()
        .map(|(parent, child)| (parent.as_str(), child.as_str()))
        .chain(proposed_edges(structure).map(|(child, parent)| (parent, child)));
    if let Some(cycle) = concepts_in_cycles(edges) {
        return invalid(format!(
            "these prerequisites go round in a circle: {}",
            cycle.join(", ")
        ));
    }
    Ok(())
}

/// The concepts on a cycle of (parent, child) edges, or `None` if there is none.
/// Kahn's algorithm: whatever can't be taken in prerequisite order is on, or behind,
/// a cycle.
fn concepts_in_cycles<'a>(edges: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Vec<&'a str>> {
    let mut parents_left: BTreeMap<&str, usize> = BTreeMap::new();
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for (parent, child) in edges {
        parents_left.entry(parent).or_default();
        *parents_left.entry(child).or_default() += 1;
        children.entry(parent).or_default().push(child);
    }
    let mut ready: Vec<&str> = parents_left
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(name, _)| *name)
        .collect();
    while let Some(name) = ready.pop() {
        for child in children.get(name).into_iter().flatten() {
            let left = parents_left.get_mut(child).expect("every child is counted");
            *left -= 1;
            if *left == 0 {
                ready.push(child);
            }
        }
        parents_left.remove(name);
    }
    let stuck: Vec<&str> = parents_left.into_keys().collect();
    (!stuck.is_empty()).then_some(stuck)
}

#[cfg(test)]
mod tests {
    use super::super::testing::library;
    use super::*;

    fn concept(name: &str, prerequisites: &[&str]) -> ProposedConcept {
        ProposedConcept {
            name: name.into(),
            scope: format!("About {name}"),
            prerequisites: prerequisites.iter().map(|p| p.to_string()).collect(),
        }
    }

    fn structure(areas: &[(&str, Vec<ProposedConcept>)]) -> Structure {
        Structure {
            areas: areas
                .iter()
                .map(|(name, concepts)| ProposedArea {
                    name: name.to_string(),
                    concepts: concepts.clone(),
                })
                .collect(),
        }
    }

    #[test]
    fn applies_areas_concepts_and_prerequisites() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let proposal = structure(&[
            (
                "JavaScript",
                vec![concept("Closures", &[]), concept("Event loop", &[])],
            ),
            (
                "React",
                vec![concept("Effects", &["Closures", "Event loop"])],
            ),
        ]);

        let applied = library.apply_structure(subject.id, &proposal).unwrap();
        assert_eq!((applied.new_areas, applied.new_concepts), (2, 3));
        let map = library.subject_map(subject.id).unwrap();
        let names: Vec<_> = map.areas.iter().map(|a| a.area.name.as_str()).collect();
        assert_eq!(names, ["JavaScript", "React"]);
        assert_eq!(map.areas[1].concepts[0].scope, "About Effects");
        assert_eq!(map.prerequisites.len(), 2);
        assert_eq!(applied.concept_ids.len(), 3);
    }

    #[test]
    fn matches_what_exists_and_adds_the_rest() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "JavaScript", Level::DEFAULT_TARGET)
            .unwrap();
        let closures = library.create_concept(area.id, "Closures", "mine").unwrap();

        let proposal = structure(&[
            ("JavaScript", vec![concept("Closures", &[])]),
            ("React", vec![concept("Effects", &["Closures"])]),
        ]);
        let applied = library.apply_structure(subject.id, &proposal).unwrap();
        assert_eq!((applied.new_areas, applied.new_concepts), (1, 1));
        assert_eq!(applied.concept_ids[0], closures.id);
        assert_eq!(
            library.concept(closures.id).unwrap().scope,
            "mine",
            "existing concepts are kept as they are"
        );

        // Applying the same structure again changes nothing.
        let again = library.apply_structure(subject.id, &proposal).unwrap();
        assert_eq!((again.new_areas, again.new_concepts), (0, 0));
    }

    #[test]
    fn refuses_broken_structures_without_changing_anything() {
        let (_dir, mut library) = library();
        let subject = library.create_subject("Frontend", "").unwrap();
        let area = library
            .create_area(subject.id, "JavaScript", Level::DEFAULT_TARGET)
            .unwrap();
        let scope = library.create_concept(area.id, "Scope", "").unwrap();
        let closures = library.create_concept(area.id, "Closures", "").unwrap();
        library.add_prerequisite(scope.id, closures.id).unwrap();

        let cases = [
            structure(&[]),
            structure(&[(" ", vec![concept("A", &[])])]),
            structure(&[("X", vec![concept("A", &[])]), ("X", vec![])]),
            structure(&[("X", vec![concept("A", &[]), concept("A", &[])])]),
            structure(&[("X", vec![concept("A", &["A"])])]),
            structure(&[("X", vec![concept("A", &["Nowhere"])])]),
            structure(&[("X", vec![concept("A", &["B"]), concept("B", &["A"])])]),
            // A cycle through the subject's own prerequisite: Scope → Closures → Scope.
            structure(&[("JavaScript", vec![concept("Scope", &["Closures"])])]),
        ];
        for proposal in &cases {
            let result = library.apply_structure(subject.id, proposal);
            assert!(
                matches!(result, Err(Error::Invalid(_))),
                "{proposal:?} gave {result:?}"
            );
        }
        let map = library.subject_map(subject.id).unwrap();
        assert_eq!(map.areas.len(), 1);
        assert_eq!(map.areas[0].concepts.len(), 2);
    }

    #[test]
    fn a_cycle_is_named() {
        let edges = [("A", "B"), ("B", "C"), ("C", "A"), ("D", "A")];
        assert_eq!(
            concepts_in_cycles(edges.into_iter()),
            Some(vec!["A", "B", "C"])
        );
        assert_eq!(
            concepts_in_cycles([("A", "B"), ("A", "C"), ("B", "C")].into_iter()),
            None
        );
    }
}
