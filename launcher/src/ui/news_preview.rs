use iced::widget::{column, container, markdown, scrollable};
use iced::{Color, Length, Theme};

use crate::{Message, ui::NewsItem};

/// Text size of the notice; its headings stay close to it, the panel is narrow.
const TEXT_SIZE: f32 = 18.0;

/// The selected notice, drawn from its Markdown: headings, bold, italics, lists
/// and links (a click opens the link), instead of the raw text with its `#` and
/// `**`.
pub fn news_preview(
    item: &'_ NewsItem,
    width: Length,
    height: Length,
) -> container::Container<'_, Message, Theme> {
    let mut settings = markdown::Settings::with_text_size(TEXT_SIZE);
    settings.h1_size = (TEXT_SIZE * 1.3).into();
    settings.h2_size = (TEXT_SIZE * 1.15).into();
    settings.h3_size = TEXT_SIZE.into();
    let notice = markdown::view(
        &item.markdown,
        settings,
        markdown::Style::from_palette(Theme::Dark.palette()),
    )
    .map(Message::OpenNewsLink);

    let markdown_box = container(notice)
        .padding(iced::Padding {
            top: 4.0,
            right: 16.0,
            bottom: 8.0,
            left: 4.0,
        })
        .width(Length::Fill)
        // the notice's text takes the box's colour
        .style(|_| container::Style {
            text_color: Some(Color::from_rgb8(236, 232, 220)),
            ..container::Style::default()
        });

    let content = column![markdown_box].spacing(10).width(Length::Fill);

    container(scrollable(content).height(Length::Fill).width(Length::Fill))
        .padding(iced::Padding {
            top: 26.0,
            right: 8.0,
            bottom: 10.0,
            left: 10.0,
        })
        .width(width)
        .height(height)
        .clip(true)
        .style(|_| container::Style {
            ..container::Style::default()
        })
}
