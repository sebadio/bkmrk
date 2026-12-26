//! Self-animating loading-dot spinner.
//!
//! The spinner schedules its own redraws from `RedrawRequested` events instead
//! of bouncing a global tick message through `App`, so loading indicators do
//! not rebuild the whole interface tree.

use iced::advanced::widget::{self, Tree, tree};
use iced::advanced::{Layout, layout, mouse, renderer};
use iced::time::{Duration, Instant};
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, Widget, window};

struct Spinner {
    size: f32,
    color: Color,
}

struct SpinnerState {
    started: Instant,
    phase: usize,
}

impl widget::Meta for Spinner {}

impl<Message, Theme, Renderer> widget::Widget<Message, Theme, Renderer> for Spinner
where
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<SpinnerState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(SpinnerState {
            started: Instant::now(),
            phase: 0,
        })
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fixed(self.size),
            height: Length::Fixed(self.size),
        }
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) {
        tree.size = layout::atomic(limits, Length::Fixed(self.size), Length::Fixed(self.size));
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _layout: Layout,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        shell: &mut iced::advanced::Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<SpinnerState>();
            let elapsed = now.saturating_duration_since(state.started);
            state.phase = (elapsed.as_millis() / 90) as usize;
            shell.request_redraw_at(*now + Duration::from_millis(90));
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        const DOTS: usize = 8;
        let bounds = layout.bounds();
        let center_x = bounds.x + bounds.width / 2.0;
        let center_y = bounds.y + bounds.height / 2.0;
        let radius = self.size * 0.30;
        let dot = (self.size * 0.15).max(2.0);
        let phase = tree.state.downcast_ref::<SpinnerState>().phase % DOTS;

        for index in 0..DOTS {
            let angle =
                index as f32 * std::f32::consts::TAU / DOTS as f32 - std::f32::consts::FRAC_PI_2;
            let step = (index + DOTS - phase) % DOTS;
            let alpha = 0.16 + 0.84 * (step as f32 / (DOTS - 1) as f32);
            let x = center_x + angle.cos() * radius - dot / 2.0;
            let y = center_y + angle.sin() * radius - dot / 2.0;

            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x,
                        y,
                        width: dot,
                        height: dot,
                    },
                    border: Border {
                        radius: (dot / 2.0).into(),
                        ..Border::default()
                    },
                    ..renderer::Quad::default()
                },
                self.color.scale_alpha(alpha),
            );
        }
    }
}

/// Build a self-animating spinner with the given size and color.
pub(crate) fn spinner<M: 'static>(size: f32, color: Color) -> Element<'static, M> {
    Spinner { size, color }.boxed()
}
