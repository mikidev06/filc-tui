//! Client and data types for the public Filc API (https://filc.petrik.hu/api).

use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use serde::Deserialize;
use serde::de::DeserializeOwned;

const BASE_URL: &str = "https://filc.petrik.hu/api/timetable";

#[derive(Debug, Clone, Deserialize)]
pub struct Timetable {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Cohort {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Teacher {
    pub id: String,
    pub first_name: String,
    pub last_name: String,
    pub short: String,
}

impl Teacher {
    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Classroom {
    pub id: String,
    pub name: String,
    pub short: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Period {
    pub period: i32,
    pub start_time: String,
    pub end_time: String,
}

impl Period {
    /// "08:00:00" -> "08:00"
    pub fn start(&self) -> &str {
        self.start_time.get(..5).unwrap_or(&self.start_time)
    }
    pub fn end(&self) -> &str {
        self.end_time.get(..5).unwrap_or(&self.end_time)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Day {
    pub days: Vec<String>,
}

impl Day {
    /// ISO weekday number (1 = Monday).
    pub fn weekday(&self) -> u32 {
        self.days.first().and_then(|d| d.parse().ok()).unwrap_or(0)
    }
}

/// Subject, teacher or classroom reference embedded in a lesson.
#[derive(Debug, Clone, Deserialize)]
pub struct Named {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub short: String,
}

/// Lessons from `getFor*` embed cohort objects, while substitutions and
/// moved lessons embed plain cohort names.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum CohortRef {
    Name(String),
    Object { name: String },
}

impl CohortRef {
    pub fn name(&self) -> &str {
        match self {
            CohortRef::Name(n) | CohortRef::Object { name: n } => n,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub name: String,
    #[serde(default)]
    pub entire_class: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Lesson {
    pub id: String,
    #[serde(default)]
    pub classrooms: Vec<Named>,
    #[serde(default)]
    pub cohorts: Vec<CohortRef>,
    pub day: Day,
    pub period: Period,
    pub subject: Option<Named>,
    #[serde(default)]
    pub teachers: Vec<Named>,
    #[serde(default)]
    pub groups: Vec<Group>,
}

impl Lesson {
    pub fn subject_short(&self) -> &str {
        self.subject.as_ref().map_or("?", |s| s.short.as_str())
    }
    pub fn subject_name(&self) -> &str {
        self.subject.as_ref().map_or("?", |s| s.name.as_str())
    }
    pub fn rooms_short(&self) -> String {
        join(self.classrooms.iter().map(|c| c.short.as_str()))
    }
    pub fn rooms_long(&self) -> String {
        join(self.classrooms.iter().map(|c| c.name.as_str()))
    }
    pub fn teachers_short(&self) -> String {
        join(self.teachers.iter().map(|t| t.short.as_str()))
    }
    pub fn teachers_long(&self) -> String {
        join(self.teachers.iter().map(|t| t.name.as_str()))
    }
    pub fn cohort_names(&self) -> String {
        join(self.cohorts.iter().map(|c| c.name()))
    }
    /// Group names, omitting groups that cover the whole class.
    pub fn group_names(&self) -> String {
        join(
            self.groups
                .iter()
                .filter(|g| !g.entire_class)
                .map(|g| g.name.as_str()),
        )
    }
    pub fn has_teacher(&self, id: &str) -> bool {
        self.teachers.iter().any(|t| t.id.as_deref() == Some(id))
    }
    pub fn has_room(&self, id: &str) -> bool {
        self.classrooms.iter().any(|c| c.id.as_deref() == Some(id))
    }
    pub fn has_cohort(&self, name: &str) -> bool {
        self.cohorts.iter().any(|c| c.name() == name)
    }

    /// Whether `other` (a lesson referenced by a substitution or moved lesson)
    /// refers to this timetable lesson. IDs change whenever a timetable is
    /// re-imported, so fall back to comparing slot, subject, classes and
    /// teachers. Callers should prefer an exact ID match over this fallback.
    pub fn same_as(&self, other: &Lesson) -> bool {
        if self.id == other.id {
            return true;
        }
        let subject = |l: &Lesson| l.subject.as_ref().and_then(|s| s.id.clone());
        // Parallel groups share subject and slot but not teachers.
        let teachers_overlap = self.teachers.is_empty()
            || other.teachers.is_empty()
            || other
                .teachers
                .iter()
                .any(|t| t.id.as_deref().is_some_and(|id| self.has_teacher(id)));
        self.day.weekday() == other.day.weekday()
            && self.period.period == other.period.period
            && subject(self) == subject(other)
            && other.cohorts.iter().any(|c| self.has_cohort(c.name()))
            && teachers_overlap
    }
}

fn join<'a>(it: impl Iterator<Item = &'a str>) -> String {
    it.collect::<Vec<_>>().join(", ")
}

#[derive(Debug, Clone, Deserialize)]
pub struct Substitution {
    pub comment: Option<String>,
    pub date: String,
    /// `None` means the lessons are cancelled.
    pub substituter: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubstitutionEntry {
    #[serde(default)]
    pub lessons: Vec<Lesson>,
    pub substitution: Substitution,
    pub teacher: Option<Teacher>,
}

impl SubstitutionEntry {
    pub fn date(&self) -> Option<NaiveDate> {
        parse_date(&self.substitution.date)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct MovedLesson {
    pub comment: Option<String>,
    pub date: String,
}

/// Lessons moved to another slot and/or room. `day_definition`, `period` and
/// `classroom` describe the new slot; `moved_lesson.date` is the affected day.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedEntry {
    pub classroom: Option<Classroom>,
    pub day_definition: Option<Day>,
    #[serde(default)]
    pub lessons: Vec<Lesson>,
    pub moved_lesson: MovedLesson,
    pub period: Option<Period>,
}

impl MovedEntry {
    pub fn date(&self) -> Option<NaiveDate> {
        parse_date(&self.moved_lesson.date)
    }
}

/// Dates come as "2026-09-22T00:00:00.000Z"; only the date part matters.
fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: Option<T>,
    #[serde(default)]
    success: bool,
    error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize)]
pub enum TargetKind {
    Class,
    Teacher,
    Room,
}

impl TargetKind {
    pub const ALL: [TargetKind; 3] = [TargetKind::Class, TargetKind::Teacher, TargetKind::Room];

    pub fn label(self) -> &'static str {
        match self {
            TargetKind::Class => "Class",
            TargetKind::Teacher => "Teacher",
            TargetKind::Room => "Room",
        }
    }
}

#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
}

impl Client {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        Client { agent }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{BASE_URL}{path}");
        let envelope: Envelope<T> = self
            .agent
            .get(&url)
            .call()
            .with_context(|| format!("GET {url}"))?
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_json()
            .with_context(|| format!("decoding {url}"))?;
        match envelope.data {
            Some(data) if envelope.success => Ok(data),
            _ => bail!(
                "{url}: {}",
                envelope.error.unwrap_or_else(|| "request failed".into())
            ),
        }
    }

    pub fn latest_timetable(&self) -> Result<Timetable> {
        self.get("/timetables/latestValid")
    }

    pub fn cohorts(&self, timetable_id: &str) -> Result<Vec<Cohort>> {
        self.get(&format!("/cohorts/getAllForTimetable/{timetable_id}"))
    }

    pub fn teachers(&self) -> Result<Vec<Teacher>> {
        self.get("/teachers/getAll")
    }

    pub fn classrooms(&self) -> Result<Vec<Classroom>> {
        self.get("/classrooms/getAll")
    }

    pub fn periods(&self, timetable_id: &str) -> Result<Vec<Period>> {
        self.get(&format!("/periods/getAll?timetableId={timetable_id}"))
    }

    pub fn substitutions(&self) -> Result<Vec<SubstitutionEntry>> {
        self.get("/substitutions")
    }

    pub fn moved_lessons(&self) -> Result<Vec<MovedEntry>> {
        self.get("/movedLessons")
    }

    pub fn lessons(&self, kind: TargetKind, id: &str, timetable_id: &str) -> Result<Vec<Lesson>> {
        let endpoint = match kind {
            TargetKind::Class => "getForCohort",
            TargetKind::Teacher => "getForTeacher",
            TargetKind::Room => "getForRoom",
        };
        self.get(&format!(
            "/lessons/{endpoint}/{id}?timetableId={timetable_id}"
        ))
    }
}
