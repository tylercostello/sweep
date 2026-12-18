//! Sweep — Indian card game for 4 players in 2 teams, in Rust compiled to WebAssembly.

pub mod ai;
pub mod cards;
pub mod coach;
pub mod expert;
pub mod game;
pub mod lessons;
pub mod moves;
pub mod platform;
pub mod ui;

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;

    /// The whole app. JS calls `render()` to get HTML and `act()` when something is tapped.
    #[wasm_bindgen]
    pub struct App {
        ui: crate::ui::Ui,
    }

    #[wasm_bindgen]
    impl App {
        #[wasm_bindgen(constructor)]
        pub fn new() -> App {
            App {
                ui: crate::ui::Ui::new(),
            }
        }
        pub fn render(&self) -> String {
            self.ui.render()
        }
        pub fn act(&mut self, action: &str, arg: &str) {
            self.ui.act(action, arg)
        }
        pub fn needs_cpu(&self) -> bool {
            self.ui.needs_cpu()
        }
        pub fn cpu_delay(&self) -> u32 {
            self.ui.cpu_delay()
        }
        pub fn cpu_step(&mut self) {
            self.ui.cpu_step()
        }
    }

    impl Default for App {
        fn default() -> Self {
            Self::new()
        }
    }
}

#[cfg(test)]
mod tests;
