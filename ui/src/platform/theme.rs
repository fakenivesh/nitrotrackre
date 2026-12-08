use std::time::{SystemTime, UNIX_EPOCH};

use backend::database::Database;
use ratatui::{
    style::{Color, Modifier, Style},
    widgets::{Block, BorderType, Borders},
};

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub accent: Color,
    pub accent_secondary: Color,
    pub border: Color,
    pub border_focused: Color,
    pub text: Color,
    pub muted: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub info: Color,
    pub highlight_bg: Color,
    pub highlight_fg: Color,
    pub favorite: Color,
}

pub const THEMES: &[Theme] = &[
    Theme {
        name: "Tokyo Night",
        accent: Color::Rgb(122, 162, 247),
        accent_secondary: Color::Rgb(187, 154, 247),
        border: Color::Rgb(65, 72, 104),
        border_focused: Color::Rgb(122, 162, 247),
        text: Color::Rgb(192, 202, 245),
        muted: Color::Rgb(115, 122, 162),
        success: Color::Rgb(158, 206, 106),
        warning: Color::Rgb(224, 175, 104),
        danger: Color::Rgb(247, 118, 142),
        info: Color::Rgb(125, 207, 255),
        highlight_bg: Color::Rgb(122, 162, 247),
        highlight_fg: Color::Rgb(22, 22, 30),
        favorite: Color::Rgb(224, 175, 104),
    },
    Theme {
        name: "Catppuccin Mocha",
        accent: Color::Rgb(203, 166, 247),
        accent_secondary: Color::Rgb(245, 194, 231),
        border: Color::Rgb(88, 91, 112),
        border_focused: Color::Rgb(137, 180, 250),
        text: Color::Rgb(205, 214, 244),
        muted: Color::Rgb(147, 153, 178),
        success: Color::Rgb(166, 227, 161),
        warning: Color::Rgb(249, 226, 175),
        danger: Color::Rgb(243, 139, 168),
        info: Color::Rgb(137, 220, 235),
        highlight_bg: Color::Rgb(203, 166, 247),
        highlight_fg: Color::Rgb(24, 24, 37),
        favorite: Color::Rgb(249, 226, 175),
    },
    Theme {
        name: "Gruvbox Dark",
        accent: Color::Rgb(254, 128, 25),
        accent_secondary: Color::Rgb(250, 189, 47),
        border: Color::Rgb(102, 92, 84),
        border_focused: Color::Rgb(254, 128, 25),
        text: Color::Rgb(235, 219, 178),
        muted: Color::Rgb(168, 153, 132),
        success: Color::Rgb(184, 187, 38),
        warning: Color::Rgb(250, 189, 47),
        danger: Color::Rgb(251, 73, 52),
        info: Color::Rgb(131, 165, 152),
        highlight_bg: Color::Rgb(250, 189, 47),
        highlight_fg: Color::Rgb(40, 40, 40),
        favorite: Color::Rgb(250, 189, 47),
    },
    Theme {
        name: "Nord",
        accent: Color::Rgb(136, 192, 208),
        accent_secondary: Color::Rgb(129, 161, 193),
        border: Color::Rgb(76, 86, 106),
        border_focused: Color::Rgb(136, 192, 208),
        text: Color::Rgb(229, 233, 240),
        muted: Color::Rgb(143, 155, 179),
        success: Color::Rgb(163, 190, 140),
        warning: Color::Rgb(235, 203, 139),
        danger: Color::Rgb(191, 97, 106),
        info: Color::Rgb(143, 188, 187),
        highlight_bg: Color::Rgb(136, 192, 208),
        highlight_fg: Color::Rgb(46, 52, 64),
        favorite: Color::Rgb(235, 203, 139),
    },
    Theme {
        name: "Dracula",
        accent: Color::Rgb(189, 147, 249),
        accent_secondary: Color::Rgb(255, 121, 198),
        border: Color::Rgb(98, 114, 164),
        border_focused: Color::Rgb(189, 147, 249),
        text: Color::Rgb(248, 248, 242),
        muted: Color::Rgb(148, 163, 208),
        success: Color::Rgb(80, 250, 123),
        warning: Color::Rgb(241, 250, 140),
        danger: Color::Rgb(255, 85, 85),
        info: Color::Rgb(139, 233, 253),
        highlight_bg: Color::Rgb(255, 121, 198),
        highlight_fg: Color::Rgb(40, 42, 54),
        favorite: Color::Rgb(241, 250, 140),
    },
    Theme {
        name: "Rosé Pine",
        accent: Color::Rgb(235, 188, 186),
        accent_secondary: Color::Rgb(196, 167, 231),
        border: Color::Rgb(82, 79, 103),
        border_focused: Color::Rgb(235, 188, 186),
        text: Color::Rgb(224, 222, 244),
        muted: Color::Rgb(144, 140, 170),
        success: Color::Rgb(156, 207, 216),
        warning: Color::Rgb(246, 193, 119),
        danger: Color::Rgb(235, 111, 146),
        info: Color::Rgb(49, 116, 143),
        highlight_bg: Color::Rgb(235, 188, 186),
        highlight_fg: Color::Rgb(25, 23, 36),
        favorite: Color::Rgb(246, 193, 119),
    },
    Theme {
        name: "Kanagawa",
        accent: Color::Rgb(126, 156, 216),
        accent_secondary: Color::Rgb(220, 165, 97),
        border: Color::Rgb(84, 84, 109),
        border_focused: Color::Rgb(126, 156, 216),
        text: Color::Rgb(220, 215, 186),
        muted: Color::Rgb(147, 138, 169),
        success: Color::Rgb(152, 187, 108),
        warning: Color::Rgb(230, 195, 132),
        danger: Color::Rgb(228, 104, 118),
        info: Color::Rgb(122, 168, 159),
        highlight_bg: Color::Rgb(220, 165, 97),
        highlight_fg: Color::Rgb(31, 31, 40),
        favorite: Color::Rgb(230, 195, 132),
    },
    Theme {
        name: "Everforest",
        accent: Color::Rgb(167, 192, 128),
        accent_secondary: Color::Rgb(131, 192, 146),
        border: Color::Rgb(86, 99, 95),
        border_focused: Color::Rgb(167, 192, 128),
        text: Color::Rgb(211, 198, 170),
        muted: Color::Rgb(133, 146, 137),
        success: Color::Rgb(167, 192, 128),
        warning: Color::Rgb(219, 188, 127),
        danger: Color::Rgb(230, 126, 128),
        info: Color::Rgb(127, 187, 179),
        highlight_bg: Color::Rgb(167, 192, 128),
        highlight_fg: Color::Rgb(39, 46, 51),
        favorite: Color::Rgb(219, 188, 127),
    },
];

const LAST_THEME_KEY: &str = "last_theme_index";

/// Pick a theme different from the previous launch and persist its index.
pub fn pick_startup_theme(db: &Database) -> (usize, Theme) {
    let prev = db
        .get_setting(LAST_THEME_KEY)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<usize>().ok());

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(1);
    let step = (nanos % (THEMES.len() - 1)).max(1);
    let index = match prev {
        Some(last) => (last + step) % THEMES.len(),
        None => nanos % THEMES.len(),
    };
    let _ = db.set_setting(LAST_THEME_KEY, &index.to_string());
    (index, THEMES[index])
}

pub fn next_theme(db: &Database, current: usize) -> (usize, Theme) {
    let index = (current + 1) % THEMES.len();
    let _ = db.set_setting(LAST_THEME_KEY, &index.to_string());
    (index, THEMES[index])
}

impl Theme {
    pub fn block<'a>(&self, title: impl Into<ratatui::text::Line<'a>>, focused: bool) -> Block<'a> {
        let border_color = if focused {
            self.border_focused
        } else {
            self.border
        };
        let title_style = if focused {
            Style::default()
                .fg(self.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(self.text)
                .add_modifier(Modifier::BOLD)
        };
        Block::default()
            .title(title)
            .title_style(title_style)
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(border_color))
    }

    pub fn highlight_style(&self) -> Style {
        Style::default()
            .fg(self.highlight_fg)
            .bg(self.highlight_bg)
            .add_modifier(Modifier::BOLD)
    }

    pub fn status_style(&self, status: &str) -> Style {
        let color = match status {
            "completed" => self.success,
            "in_progress" | "in progress" => self.accent,
            "on_hold" | "on hold" => self.warning,
            "dropped" => self.danger,
            "planned" => self.info,
            _ => self.muted,
        };
        Style::default().fg(color)
    }

    pub fn media_type_style(&self, kind: &str) -> Style {
        let color = match kind {
            "anime" => self.accent,
            "manga" => self.accent_secondary,
            "novel" => self.info,
            "movie" => self.warning,
            "game" => self.success,
            _ => self.muted,
        };
        Style::default().fg(color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_theme_changes_every_launch() {
        let db = Database::init_at(":memory:");
        let (first_idx, first) = pick_startup_theme(&db);
        let (second_idx, second) = pick_startup_theme(&db);
        assert_ne!(first_idx, second_idx);
        assert_ne!(first.name, second.name);

        let (third_idx, _) = next_theme(&db, second_idx);
        assert_eq!(third_idx, (second_idx + 1) % THEMES.len());
    }
}
