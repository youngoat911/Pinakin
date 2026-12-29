//! Renders `packaging/man/pinakin.1` from the clap definitions.

use std::io::{self, Write};

use clap::Command;
use clap_mangen::Man;

/// One page: the main command, then a section for each visible subcommand.
pub fn render(mut cmd: Command, out: &mut dyn Write) -> io::Result<()> {
    cmd = cmd.disable_help_subcommand(true);
    cmd.build();
    // No version in the header, so a release doesn't make the page stale.
    let main = Man::new(cmd.clone()).source("Pinakin").manual("User Commands").date(" ");
    main.render_title(out)?;
    main.render_name_section(out)?;
    main.render_synopsis_section(out)?;
    main.render_description_section(out)?;
    main.render_options_section(out)?;

    for sub in cmd.get_subcommands().filter(|c| !c.is_hide_set()) {
        let name = format!("pinakin {}", sub.get_name());
        writeln!(out, ".SH \"{}\"", name.to_uppercase())?;
        let page = Man::new(sub.clone().bin_name(name));
        let mut part = Vec::new();
        page.render_description_section(&mut part)?;
        page.render_synopsis_section(&mut part)?;
        if sub.get_arguments().any(|a| !a.is_hide_set()) {
            page.render_options_section(&mut part)?;
        }
        // Sections of a subcommand become subsections of the page.
        out.write_all(String::from_utf8_lossy(&part).replace(".SH ", ".SS ").as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use crate::Cli;

    #[test]
    fn man_page_is_up_to_date() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/man/pinakin.1");
        let committed = std::fs::read_to_string(path).unwrap_or_default();
        let mut page = Vec::new();
        super::render(Cli::command(), &mut page).unwrap();
        // Git may check the file out with CRLF on Windows.
        assert!(
            String::from_utf8(page).unwrap() == committed.replace('\r', ""),
            "run: cargo run -p pinakin-cli -- man > packaging/man/pinakin.1"
        );
    }
}
