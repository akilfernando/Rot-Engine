//! Short, non-blocking question exchange for an editor-hosted provider.
use rot_support::agent_brief::{MAX_CHARS, MAX_CHOICES, REQUEST};
use serde_json::{json, Value};

pub(super) fn definition() -> Value {
    let choices = |description: &str| {
        json!({
            "type":"array", "items":{"type":"string","minLength":1,"maxLength":MAX_CHARS},
            "minItems":2,"maxItems":MAX_CHOICES,"uniqueItems":true,"description":description
        })
    };
    json!({
        "name": REQUEST,
        "inputSchema":super::object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "checks":{"type":"array","maxItems":16,"items":super::object_schema(json!({
                "milestone":{"type":"integer","minimum":1,"maximum":4},
                "variable":{"type":"string","maxLength":128},"button":{"type":"string","maxLength":128},
                "before":{"type":["number","string","boolean"]},"after":{"type":["number","string","boolean"]}
            }),vec!["milestone","variable","button","before","after"]),
            "description":"Committed Game Variable transitions on one Button action press. Number milestones from 1. Each listed transition must pass."},
            "creator_review":{"type":"boolean","description":"Require creator approval for subjective results. Always required on milestones without runtime checks."},
            "mechanics":choices("Distinct playable rule sets. Recommend the first. Include scoring, turn rules, modifiers and progression when relevant."),
            "presentation":choices("Visual direction, controls and motion for each choice. Recommend the first."),
            "milestones":choices("Ordered, testable deliverables. First a playable vertical slice, then a wider prototype, through completion. Each must fit one line.")
        }),vec!["expected_session_token","expected_revision","mechanics","presentation","milestones"]),
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}
    })
}

pub(super) fn progress() -> Value {
    json!({
        "name":rot_support::agent_brief::PROGRESS,
        "inputSchema":super::object_schema(json!({
            "expected_session_token":{"type":"string","minLength":1,"maxLength":256},
            "expected_revision":{"type":"string","pattern":"^(0|[1-9][0-9]*)$","maxLength":20},
            "action":{"enum":["update","blocked","decision","review"]},
            "step":{"type":"string","minLength":1,"maxLength":MAX_CHARS},
            "next":{"type":"string","minLength":1,"maxLength":MAX_CHARS}
        }),vec!["expected_session_token","expected_revision","action","step","next"]),
        "annotations":{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::ready, tool_catalog};

    #[test]
    fn goals_require_distinct_typed_endpoints_and_never_accept_completion_claims() {
        use rot_support::agent_brief::{Progress, Proposal};
        let mut request = json!({"expected_session_token":"counter","expected_revision":"4",
            "mechanics":["Count","Race"],"presentation":["Mouse","Keyboard"],
            "milestones":["Increment","Finish"],
            "checks":[{"milestone":1,"variable":"presses","button":"press","before":0,"after":1}]});
        assert!(Proposal::parse(&request).is_some());
        for (key, bad) in [
            ("milestone", json!(3)),
            ("before", json!(1)),
            ("after", json!("1")),
            ("button", json!(" ")),
            ("value", json!(true)),
        ] {
            let mut changed = request.clone();
            changed["checks"][0][key] = bad;
            assert!(Proposal::parse(&changed).is_none());
        }
        request["checks"] = json!([request["checks"][0], request["checks"][0]]);
        assert!(Proposal::parse(&request).is_none());
        let mut report = json!({"expected_session_token":"counter","expected_revision":"4",
            "step":"Inspect results","next":"Test another input","action":"update"});
        assert!(Progress::parse(&report).is_some());
        report["action"] = json!("done");
        assert!(Progress::parse(&report).is_none());
        report["action"] = json!("review");
        report["evidence"] = json!("I checked it");
        assert!(Progress::parse(&report).is_none());
    }

    #[test]
    fn agent_brief_is_typed_and_requires_explicit_current_guards() {
        let mut server = ready();
        let mut call = |args: Value, bridge: &mut dyn FnMut(&str, &Value) -> Value| {
            tool_catalog::handle(
                &mut server,
                &json!({"action":"call","name":REQUEST,"arguments":args}),
                &mut |name, args| bridge(name, args),
            )
        };
        let valid = json!({"expected_session_token":"scene","expected_revision":"3",
            "mechanics":["Draw","Stud"],"presentation":["Paper","Ink"],
            "milestones":["Play one complete round","Win a tournament"]});
        let result = call(valid.clone(), &mut |op, args| {
            assert_eq!(op, REQUEST);
            assert_eq!(args, &valid);
            json!({"ok":true,"result":{"status":"awaiting_answers"}})
        });
        assert_eq!(result["result"]["status"], "awaiting_answers");
        for (field, bad) in [
            ("mechanics", json!(["one"])),
            ("mechanics", json!(["one", " one "])),
            ("milestones", json!(["x", "  "])),
            ("presentation", json!(["x", "a".repeat(MAX_CHARS + 1)])),
            ("expected_revision", json!("01")),
            ("unexpected", json!(true)),
        ] {
            let mut args = valid.clone();
            args[field] = bad;
            assert_eq!(
                call(args, &mut |_, _| unreachable!())["error"]["code"],
                "invalid_arguments"
            );
        }
        let mut missing = valid;
        missing.as_object_mut().unwrap().remove("expected_revision");
        assert_eq!(
            call(missing, &mut |_, _| unreachable!())["error"]["code"],
            "invalid_arguments"
        );
    }
}
