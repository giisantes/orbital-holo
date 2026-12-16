//! "Find out more" links for a satellite.
//!
//! Security: links come only from this fixed list of sites, with nothing but
//! the NORAD ID (a number, enforced by its `u64` type) filled in. No URL or
//! text from downloaded data ever becomes part of a link, so a tampered data
//! file can't make the panel open an arbitrary site.

/// (link text, what the site is good for, URL template with `{id}`).
const SITES: [(&str, &str, &str); 3] = [
    (
        "Heavens-Above",
        "When you can see it from where you are",
        "https://www.heavens-above.com/SatInfo.aspx?satid={id}",
    ),
    ("N2YO", "Live tracking map", "https://www.n2yo.com/?s={id}"),
    (
        "In-The-Sky.org",
        "Launch details and orbit history",
        "https://in-the-sky.org/spacecraft.php?id={id}",
    ),
];

pub struct Link {
    pub text: &'static str,
    pub hint: &'static str,
    pub url: String,
}

pub fn links_for(norad_id: u64) -> Vec<Link> {
    SITES
        .iter()
        .map(|(text, hint, template)| Link {
            text,
            hint,
            url: template.replace("{id}", &norad_id.to_string()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_https_links_from_the_id_only() {
        let links = links_for(25544);
        assert_eq!(links.len(), 3);
        assert_eq!(links[0].url, "https://www.heavens-above.com/SatInfo.aspx?satid=25544");
        assert_eq!(links[1].url, "https://www.n2yo.com/?s=25544");
        for link in &links {
            assert!(link.url.starts_with("https://"), "{}", link.url);
            assert!(!link.url.contains("{id}"), "unfilled template: {}", link.url);
        }
    }

    #[test]
    fn six_digit_catalogue_numbers_work() {
        // New objects get 6-digit numbers (100000+) once 69999 is used up;
        // nothing here assumes five digits.
        assert!(links_for(100_123)[0].url.ends_with("satid=100123"));
    }
}
