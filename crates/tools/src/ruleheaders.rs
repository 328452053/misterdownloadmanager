//! The site rules' headers (Options → Connection → Site rules, #1778) as the engine asks for
//! them: for the address of each request a download makes. The app and the command line share it.

use mdm_ipc::siterules::{self, Applied, SiteRule};
use reqwest::header::{HeaderMap, HeaderName, USER_AGENT};

/// What `rules` add to a download's requests; None when none of them sets a header or a
/// User-Agent.
pub fn rule_headers(rules: &[SiteRule]) -> Option<mdm_engine::ruleheaders::RuleHeaders> {
    let rules: Vec<SiteRule> = rules
        .iter()
        .filter(|r| !r.headers.is_empty() || !r.user_agent.trim().is_empty())
        .cloned()
        .collect();
    (!rules.is_empty()).then(|| {
        mdm_engine::ruleheaders::RuleHeaders::new(move |url| {
            headers_of(&siterules::for_url(&rules, &[], url))
        })
    })
}

/// The headers `site`, what the rules give an address, adds to a request there: a rule's own
/// User-Agent before one among its headers, and none MDM sets itself (a Range).
pub(crate) fn headers_of(site: &Applied) -> HeaderMap {
    let mut out = HeaderMap::new();
    for (name, value) in &site.headers {
        // A header MDM sets itself, or one the engine couldn't send (a hand-edited
        // file), is left out.
        if siterules::RESERVED_HEADERS
            .iter()
            .any(|r| r.eq_ignore_ascii_case(name))
        {
            continue;
        }
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(name.as_bytes()),
            mdm_engine::header_value(value),
        ) {
            out.insert(n, v);
        }
    }
    // The rules' own User-Agent, before one among their headers.
    if let Some(Ok(agent)) = site.user_agent.as_deref().map(mdm_engine::header_value) {
        out.insert(USER_AGENT, agent);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_beyond_ascii_are_sent_as_typed() {
        let rules = [SiteRule {
            site: "a.test".into(),
            user_agent: "Agent/1 (Z\u{fc}rich)".into(),
            headers: vec![
                ("X-Key".into(), "cl\u{e9} \u{645}".into()),
                ("X-Broken".into(), "a\r\nX-Other: 1".into()),
            ],
            ..SiteRule::default()
        }];
        let url = "http://a.test/f".parse().unwrap();
        let sent = headers_of(&siterules::for_url(&rules, &[], &url));
        let sent = |name: &str| sent.get(name).map(|v| v.as_bytes().to_vec());
        let text = |t: &str| Some(t.as_bytes().to_vec());
        assert_eq!(sent("x-key"), text("cl\u{e9} \u{645}"));
        assert_eq!(sent("user-agent"), text("Agent/1 (Z\u{fc}rich)"));
        assert_eq!(sent("x-broken"), None, "a line break is refused");
    }

    #[test]
    fn a_rules_user_agent_comes_before_one_among_its_headers() {
        let rule = |site: &str, agent: &str| SiteRule {
            site: site.into(),
            user_agent: agent.into(),
            headers: vec![
                ("User-Agent".into(), "Header/1".into()),
                ("Range".into(), "bytes=0-".into()),
                ("X-Key".into(), "1".into()),
            ],
            ..SiteRule::default()
        };
        let rules = rule_headers(&[rule("a.test", "Rule/1"), rule("b.test", "")]).unwrap();
        let agent = |u: &str| rules.agent_at(&u.parse().unwrap());
        assert_eq!(agent("http://a.test/f").unwrap(), "Rule/1");
        assert_eq!(agent("http://b.test/f").unwrap(), "Header/1");
        assert_eq!(agent("http://c.test/f"), None);
        assert!(rule_headers(&[SiteRule::default()]).is_none());
    }
}
