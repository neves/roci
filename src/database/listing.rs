use std::collections::{HashMap, VecDeque};

use serde_json::Value;

use crate::parameters::Values;

/// The `db database list` workflow: page through the compartment's DB Homes,
/// then query each home's databases in order, applying the caller's filters
/// to every home query and the overall limit across all homes. The shared
/// client only issues the requests this state machine asks for.
pub struct Listing {
    filters: HashMap<&'static str, Vec<String>>,
    home_ids: VecDeque<String>,
    rows: Vec<Value>,
    listing_databases: bool,
    total: Option<i64>,
}

/// What the client should do after a listing response.
pub enum Advance {
    /// Request another DB Home page (the `page` parameter is bound).
    Homes,
    /// Request databases for the bound `db_home_id`.
    Databases,
    /// The listing is complete; render these rows.
    Done(Value),
}

impl Listing {
    /// Take the database filters, limit, and page out of the request
    /// parameters: filters belong to the per-home database queries, the
    /// limit applies across homes, and home paging starts from the first
    /// page. Returns `None` for commands that are not database listing.
    pub fn start(enabled: bool, params: &mut Values, total: Option<i64>) -> Option<Self> {
        if !enabled {
            return None;
        }
        let mut filters = HashMap::new();
        for name in ["display_name", "lifecycle_state", "sort_by", "sort_order"] {
            if let Some(value) = params.remove(name) {
                filters.insert(name, value);
            }
        }
        params.remove("limit");
        params.remove("page");
        Some(Self {
            filters,
            home_ids: VecDeque::new(),
            rows: Vec::new(),
            listing_databases: false,
            total,
        })
    }

    /// Feed one response (a DB Home page, then one database list per home)
    /// and bind the next request's parameters.
    pub fn advance(&mut self, params: &mut Values, data: &Value, next: Option<String>) -> Advance {
        if self.listing_databases {
            self.databases(params, data)
        } else {
            self.homes(params, data, next)
        }
    }

    fn homes(&mut self, params: &mut Values, data: &Value, next: Option<String>) -> Advance {
        self.home_ids.extend(
            data.as_array()
                .into_iter()
                .flatten()
                .filter_map(|home| home["id"].as_str().map(str::to_owned)),
        );
        if let Some(token) = next {
            params.insert("page".into(), vec![token]);
            return Advance::Homes;
        }
        self.listing_databases = true;
        if self.total.is_some_and(|limit| limit <= 0) || self.home_ids.is_empty() {
            return Advance::Done(Value::Array(Vec::new()));
        }
        for (name, values) in &self.filters {
            let target = if *name == "display_name" {
                "db_name"
            } else {
                name
            };
            params.insert(target.into(), values.clone());
        }
        params.remove("page");
        let home = self
            .home_ids
            .pop_front()
            .expect("nonempty database home list");
        params.insert("db_home_id".into(), vec![home]);
        Advance::Databases
    }

    fn databases(&mut self, params: &mut Values, data: &Value) -> Advance {
        self.rows
            .extend(data.as_array().into_iter().flatten().cloned());
        if let Some(limit) = self.total {
            self.rows.truncate(limit.max(0) as usize);
            if self.rows.len() >= limit.max(0) as usize {
                return Advance::Done(Value::Array(std::mem::take(&mut self.rows)));
            }
        }
        params.remove("page");
        if let Some(home) = self.home_ids.pop_front() {
            params.insert("db_home_id".into(), vec![home]);
            return Advance::Databases;
        }
        Advance::Done(Value::Array(std::mem::take(&mut self.rows)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values(pairs: &[(&str, &str)]) -> Values {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), vec![value.to_string()]))
            .collect()
    }

    #[test]
    fn homes_page_then_each_home_is_queried_with_filters() {
        let mut params = values(&[
            ("compartment_id", "example"),
            ("display_name", "db1"),
            ("lifecycle_state", "AVAILABLE"),
            ("limit", "10"),
            ("page", "stale"),
        ]);
        let mut listing = Listing::start(true, &mut params, Some(10)).unwrap();
        assert_eq!(params.len(), 1, "filters, limit, and page are held back");

        let advance = listing.advance(
            &mut params,
            &json!([{"id": "home-1"}]),
            Some("next-page".into()),
        );
        assert!(matches!(advance, Advance::Homes));
        assert_eq!(params["page"], ["next-page"]);

        let advance = listing.advance(&mut params, &json!([{"id": "home-2"}]), None);
        assert!(matches!(advance, Advance::Databases));
        assert_eq!(params["db_home_id"], ["home-1"]);
        assert_eq!(params["db_name"], ["db1"]);
        assert_eq!(params["lifecycle_state"], ["AVAILABLE"]);
        assert!(!params.contains_key("page"));

        let advance = listing.advance(&mut params, &json!([{"id": "db-1"}]), None);
        assert!(matches!(advance, Advance::Databases));
        assert_eq!(params["db_home_id"], ["home-2"]);

        match listing.advance(&mut params, &json!([{"id": "db-2"}]), None) {
            Advance::Done(rows) => assert_eq!(rows, json!([{"id": "db-1"}, {"id": "db-2"}])),
            _ => panic!("listing should be done"),
        }
    }

    #[test]
    fn empty_compartments_and_limits_finish_without_home_queries() {
        let mut params = values(&[("compartment_id", "example")]);
        let mut listing = Listing::start(true, &mut params, None).unwrap();
        match listing.advance(&mut params, &json!([]), None) {
            Advance::Done(rows) => assert_eq!(rows, json!([])),
            _ => panic!("empty compartment should finish"),
        }

        let mut params = values(&[("compartment_id", "example")]);
        let mut listing = Listing::start(true, &mut params, Some(1)).unwrap();
        listing.advance(
            &mut params,
            &json!([{"id": "home-1"}, {"id": "home-2"}]),
            None,
        );
        match listing.advance(&mut params, &json!([{"id": "db-1"}, {"id": "db-2"}]), None) {
            Advance::Done(rows) => assert_eq!(rows, json!([{"id": "db-1"}])),
            _ => panic!("overall limit should finish across homes"),
        }
    }
}
