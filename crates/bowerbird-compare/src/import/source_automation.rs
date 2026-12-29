//! The rules Radarr and Sonarr give their own tags by, as Automations a person can bring in.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bowerbird_automations::{Automation, AutomationForm, Trigger};
use bowerbird_core::condition::{Condition, RuleFact, RuleTest};
use bowerbird_core::{Kind, Tag, text_enum};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::import::import_source::ImportSource;

/// `/api/v3/autotagging`, only the fields read. One adds its tags when each kind of test it has
/// holds: all the `required` ones of a kind, or any one where none is.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct AutoTag {
    name: String,
    #[serde(default)]
    tags: Vec<u64>,
    #[serde(default)]
    specifications: Vec<Test>,
}

#[derive(Debug, Clone, Deserialize)]
struct Test {
    implementation: String,
    #[serde(default)]
    negate: bool,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    fields: Vec<TestField>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestField {
    name: String,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    select_options: Vec<Choice>,
}

#[derive(Debug, Clone, Deserialize)]
struct Choice {
    value: i64,
    name: String,
}

/// One of a source's rules, and why it stays there when no form can say it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SourceAutomation {
    /// Without conditions while `left_out` is set.
    pub automation: Automation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_out: Option<RuleLeftOut>,
}

text_enum! {
    /// What a source's rule tests that a form cannot.
    pub enum RuleLeftOut ("reason a rule is left out") {
        QualityProfile = "quality_profile",
        RootFolder = "root_folder",
        Monitored = "monitored",
        Runtime = "runtime",
        /// Another test, or a mix of tests no one form says.
        Other = "other",
    }
}

/// A source's rules in its order, each name its own; one that adds no tag is passed over.
pub(crate) fn rules(
    source: ImportSource,
    theirs: Vec<AutoTag>,
    labels: &HashMap<u64, String>,
) -> Vec<SourceAutomation> {
    let mut names = BTreeSet::new();
    (theirs.into_iter())
        .filter_map(|one| {
            let add: Vec<Tag> = (one.tags.iter())
                .filter_map(|id| labels.get(id).and_then(|label| Tag::new(label)))
                .collect();
            if add.is_empty() {
                return None;
            }
            let conditions = conditions(source, &one.specifications, labels);
            let left_out = conditions.as_ref().err().copied();
            let mut form = AutomationForm {
                conditions: conditions.unwrap_or_default(),
                add,
                ..AutomationForm::default()
            };
            let mut named = |form| Automation {
                name: own_name(&mut names, one.name.trim()),
                enabled: true,
                priority: 0,
                triggers: [Trigger::TitleIdentified, Trigger::TitleMetadataRefreshed].into(),
                form: Some(form),
                description: None,
                webhook: None,
                code: None,
            };
            let refused = |form: &AutomationForm| {
                (form.conditions.iter()).any(|one| !one.validate("").is_empty())
            };
            // Such as a language Bowerbird does not know.
            let left_out = left_out.or_else(|| refused(&form).then_some(RuleLeftOut::Other));
            if left_out.is_some() {
                form.conditions.clear();
            }
            let automation = named(form);
            Some(SourceAutomation {
                automation,
                left_out,
            })
        })
        .collect()
}

/// `name`, numbered while another rule has it.
fn own_name(names: &mut BTreeSet<String>, name: &str) -> String {
    let base = if name.is_empty() { "Rule" } else { name };
    let mut own = base.to_owned();
    let mut n = 2;
    while !names.insert(own.clone()) {
        own = format!("{base} {n}");
        n += 1;
    }
    own
}

fn conditions(
    source: ImportSource,
    tests: &[Test],
    labels: &HashMap<u64, String>,
) -> Result<Vec<Condition>, RuleLeftOut> {
    let mut kinds: BTreeMap<&str, Vec<&Test>> = BTreeMap::new();
    for test in tests {
        kinds.entry(&test.implementation).or_default().push(test);
    }
    if kinds.is_empty() {
        return Err(RuleLeftOut::Other);
    }
    let kind = match source {
        ImportSource::Radarr => Kind::Film,
        ImportSource::Sonarr => Kind::Show,
    };
    let mut all = vec![Condition {
        fact: RuleFact::Kind,
        test: RuleTest::Is,
        values: vec![kind.as_str().to_owned()],
    }];
    for tests in kinds.into_values() {
        let read = |test: &&Test| condition(test, labels);
        let required: Vec<_> = tests.iter().filter(|test| test.required).collect();
        if !required.is_empty() {
            for test in required {
                all.extend(read(test)?);
            }
            continue;
        }
        // Any one of them is enough: one condition says that only of values of one fact.
        let mut each = tests.iter().map(read);
        let mut any = each.next().ok_or(RuleLeftOut::Other)??;
        for more in each {
            let more = more?;
            match (any.as_mut_slice(), more.as_slice()) {
                ([one], [other])
                    if one.fact == other.fact
                        && one.test == RuleTest::Is
                        && other.test == RuleTest::Is =>
                {
                    one.values.extend(other.values.iter().cloned());
                }
                _ => return Err(RuleLeftOut::Other),
            }
        }
        all.extend(any);
    }
    Ok(all)
}

/// One test, as the conditions that must all hold.
fn condition(test: &Test, labels: &HashMap<u64, String>) -> Result<Vec<Condition>, RuleLeftOut> {
    let one = |fact, values: Vec<String>| {
        let test = if test.negate {
            RuleTest::IsNot
        } else {
            RuleTest::Is
        };
        Ok(vec![Condition { fact, test, values }])
    };
    let texts = || {
        let values: Vec<String> = match test.field("value") {
            Some(Value::Array(values)) => (values.iter())
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect(),
            Some(Value::String(value)) => vec![value.clone()],
            _ => Vec::new(),
        };
        if values.is_empty() {
            Err(RuleLeftOut::Other)
        } else {
            Ok(values)
        }
    };
    let number = |name| test.field(name).and_then(Value::as_i64);
    match test.implementation.as_str() {
        "GenreSpecification" => one(RuleFact::Genre, texts()?),
        "KeywordSpecification" => one(RuleFact::Keyword, texts()?),
        "StudioSpecification" => one(RuleFact::Studio, texts()?),
        "NetworkSpecification" => one(RuleFact::Network, texts()?),
        "OriginalCountrySpecification" => one(RuleFact::Country, texts()?),
        "OriginalLanguageSpecification" => {
            let name = test.chosen().ok_or(RuleLeftOut::Other)?;
            one(RuleFact::OriginalLanguage, vec![name.to_lowercase()])
        }
        "StatusSpecification" => match test.chosen().map(str::to_lowercase).as_deref() {
            Some(status @ ("continuing" | "ended")) => {
                one(RuleFact::Status, vec![status.to_owned()])
            }
            _ => Err(RuleLeftOut::Other),
        },
        "TagSpecification" => {
            let label = number("value")
                .and_then(|id| u64::try_from(id).ok())
                .and_then(|id| labels.get(&id))
                .ok_or(RuleLeftOut::Other)?;
            one(RuleFact::Tag, vec![label.clone()])
        }
        "YearSpecification" if !test.negate => match (number("min"), number("max")) {
            (Some(min), Some(max)) => Ok([(RuleTest::From, min), (RuleTest::To, max)]
                .map(|(test, year)| Condition {
                    fact: RuleFact::Year,
                    test,
                    values: vec![year.to_string()],
                })
                .into()),
            _ => Err(RuleLeftOut::Other),
        },
        "QualityProfileSpecification" => Err(RuleLeftOut::QualityProfile),
        "RootFolderSpecification" => Err(RuleLeftOut::RootFolder),
        "MonitoredSpecification" => Err(RuleLeftOut::Monitored),
        "RuntimeSpecification" => Err(RuleLeftOut::Runtime),
        _ => Err(RuleLeftOut::Other),
    }
}

impl Test {
    fn field(&self, name: &str) -> Option<&Value> {
        let field = self.fields.iter().find(|field| field.name == name)?;
        Some(&field.value)
    }

    /// The name of the choice its `value` picks.
    fn chosen(&self) -> Option<&str> {
        let field = self.fields.iter().find(|field| field.name == "value")?;
        let picked = field.value.as_i64()?;
        let choice = field
            .select_options
            .iter()
            .find(|one| one.value == picked)?;
        Some(&choice.name)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(source: ImportSource, theirs: Value) -> Value {
        let labels = HashMap::from([(1, "kids".to_owned()), (2, "Movie Night".to_owned())]);
        let theirs = serde_json::from_value(theirs).unwrap();
        serde_json::to_value(rules(source, theirs, &labels)).unwrap()
    }

    fn test(implementation: &str, value: Value) -> Value {
        json!({"implementation": implementation, "fields": [{"name": "value", "value": value}]})
    }

    fn film(conditions: Value) -> Value {
        let mut all = vec![json!({"fact": "kind", "test": "is", "values": ["film"]})];
        all.extend(conditions.as_array().unwrap().iter().cloned());
        Value::Array(all)
    }

    /// Of one kind any test is enough, unless some are required; the kinds must all hold.
    #[test]
    fn their_tests_become_conditions() {
        let mut dated = test("YearSpecification", Value::Null);
        dated["fields"] = json!([{"name": "min", "value": 1980}, {"name": "max", "value": 1989}]);
        let mut not = test("KeywordSpecification", json!(["violence"]));
        not["negate"] = json!(true);
        let mut language = test("OriginalLanguageSpecification", json!(8));
        language["fields"][0]["selectOptions"] = json!([{"value": 8, "name": "Japanese"}]);
        let rows = read(
            ImportSource::Radarr,
            json!([
                {"name": "Kids", "tags": [1, 2], "specifications": [
                    test("GenreSpecification", json!(["Family"])),
                    test("GenreSpecification", json!(["Animation"])),
                    not,
                ]},
                {"name": "Eighties", "tags": [2], "specifications": [dated, language]},
            ]),
        );
        assert_eq!(
            rows[0]["automation"]["form"]["conditions"],
            film(json!([
                {"fact": "genre", "test": "is", "values": ["Family", "Animation"]},
                {"fact": "keyword", "test": "is_not", "values": ["violence"]},
            ]))
        );
        assert_eq!(
            rows[0]["automation"]["form"]["add"],
            json!(["kids", "movie-night"])
        );
        assert_eq!(
            rows[1]["automation"]["form"]["conditions"],
            film(json!([
                {"fact": "original_language", "test": "is", "values": ["japanese"]},
                {"fact": "year", "test": "from", "values": ["1980"]},
                {"fact": "year", "test": "to", "values": ["1989"]},
            ]))
        );

        let mut both = [
            test("GenreSpecification", json!(["Family"])),
            test("GenreSpecification", json!(["Animation"])),
        ];
        for one in &mut both {
            one["required"] = json!(true);
        }
        let rows = read(
            ImportSource::Radarr,
            json!([{"name": "Kids", "tags": [1], "specifications": both}]),
        );
        assert_eq!(
            rows[0]["automation"]["form"]["conditions"],
            film(json!([
                {"fact": "genre", "test": "is", "values": ["Family"]},
                {"fact": "genre", "test": "is", "values": ["Animation"]},
            ])),
            "each required one"
        );
    }

    /// A rule no form can say is listed with why, never brought in as something wider.
    #[test]
    fn a_rule_that_cannot_be_said_is_left_out_with_its_reason() {
        let genre = || test("GenreSpecification", json!(["Family"]));
        let mut not = genre();
        not["negate"] = json!(true);
        let one =
            |name: &str, tests: Value| json!({"name": name, "tags": [1], "specifications": tests});
        let rows = read(
            ImportSource::Sonarr,
            json!([
                one("Big", json!([genre(), test("QualityProfileSpecification", json!(4))])),
                one("Big", json!([test("RootFolderSpecification", json!("/tv"))])),
                one("Either", json!([genre(), not])),
                one("Unknown", json!([test("SomethingNewSpecification", json!(1))])),
                one("Far away", json!([test("OriginalCountrySpecification", json!(["atlantis"]))])),
                one("Always", json!([])),
                {"name": "No tag", "tags": [9], "specifications": [genre()]},
                one("Family", json!([genre()])),
            ]),
        );
        let said: Vec<_> = (rows.as_array().unwrap().iter())
            .map(|row| (row["automation"]["name"].clone(), row["left_out"].clone()))
            .collect();
        assert_eq!(
            json!(said),
            json!([
                ["Big", "quality_profile"],
                ["Big 2", "root_folder"],
                ["Either", "other"],
                ["Unknown", "other"],
                ["Far away", "other"],
                ["Always", "other"],
                ["Family", null],
            ])
        );
    }
}
