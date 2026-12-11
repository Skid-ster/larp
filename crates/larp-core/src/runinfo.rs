#[cfg(test)]
mod tests {
    #[test]
    fn a_fact_is_kept_and_replaced() {
        assert_eq!(super::get("runinfo-test"), None);
        super::set("runinfo-test", "a");
        super::set("runinfo-test", String::from("b"));
        assert_eq!(super::get("runinfo-test").as_deref(), Some("b"));
    }
}
