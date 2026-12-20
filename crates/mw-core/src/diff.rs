use serde_json::{Map, Value, json};

/// Накопитель различий: поле, русское название, было, стало.
#[derive(Default)]
pub(crate) struct Diff {
    pub(crate) changes: Map<String, Value>,
    pub(crate) labels: Vec<&'static str>,
}

impl Diff {
    pub(crate) fn note(&mut self, field: &str, label: &'static str, old: Value, new: Value) {
        self.changes.insert(field.to_owned(), json!([old, new]));
        if !self.labels.contains(&label) {
            self.labels.push(label);
        }
    }
}

/// Применяет значение правки к полю и записывает различие.
macro_rules! apply {
    ($diff:ident, $m:ident, $field:ident, $label:expr, $new:expr) => {
        if let Some(new) = $new {
            if new != $m.$field {
                $diff.note(
                    stringify!($field),
                    $label,
                    ::serde_json::json!($m.$field),
                    ::serde_json::json!(new),
                );
                $m.$field = new;
            }
        }
    };
}

pub(crate) use apply;

pub(crate) fn trimmed(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::Diff;

    #[test]
    fn only_differences_are_recorded_and_labels_are_unique() {
        #[derive(Default)]
        struct Price {
            discount: i64,
            discount_bps: i64,
            urgency_fee: i64,
        }
        let mut item = Price::default();
        let mut diff = Diff::default();
        apply!(diff, item, discount, "скидка", Some(500));
        apply!(diff, item, discount_bps, "скидка", Some(50));
        apply!(diff, item, urgency_fee, "за срочность", Some(0));
        assert_eq!(diff.labels, ["скидка"]);
        assert_eq!(
            serde_json::Value::Object(diff.changes),
            serde_json::json!({
                "discount": [0, 500], "discount_bps": [0, 50]
            })
        );
        assert_eq!((item.discount, item.discount_bps), (500, 50));
    }
}
