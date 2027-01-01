use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub struct Blocker {
    code: &'static str,
    message: &'static str,
    location: Option<[u16; 5]>,
    fatal: bool,
}

impl Blocker {
    pub const fn review_only(
        code: &'static str,
        message: &'static str,
        location: Option<[u16; 5]>,
    ) -> Self {
        Self {
            code,
            message,
            location,
            fatal: false,
        }
    }

    pub const fn fatal(
        code: &'static str,
        message: &'static str,
        location: Option<[u16; 5]>,
    ) -> Self {
        Self {
            code,
            message,
            location,
            fatal: true,
        }
    }

    pub fn check(self, report: &Value, case: &str) {
        let diagnostics = report["diagnostics"].as_array().unwrap();
        let issue = diagnostics
            .iter()
            .find(|issue| {
                if self.fatal {
                    issue["severity"] == "fatal"
                } else {
                    issue["reviewOnlyCause"] == true
                }
            })
            .unwrap_or_else(|| panic!("{case}: missing diagnostic {}: {report}", self.code));
        let severity = if self.fatal { "fatal" } else { "loss" };
        let location = self.location.map(|[part, staff, voice, measure, element]| {
            json!({"part":part,"staff":staff,"voice":voice,"measure":measure,"element":element})
        });
        assert_eq!(report["editable"], false, "{case}");
        assert_eq!(report["fatal"].as_u64().unwrap() > 0, self.fatal, "{case}");
        assert_eq!(issue["severity"], severity, "{case}: {issue}");
        assert_eq!(issue["code"], self.code, "{case}: {issue}");
        assert_eq!(issue["message"], self.message, "{case}: {issue}");
        assert_eq!(
            issue["location"],
            location.unwrap_or(Value::Null),
            "{case}: {issue}"
        );
    }
}
