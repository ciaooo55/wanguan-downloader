use crate::presenter::PowerAction;
use crate::{QueueWindow, WorkbenchWindow};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use wanguan_client::{QueueProfile, DEFAULT_QUEUE_ID};

pub fn ordered_profiles(profiles: &[QueueProfile]) -> Vec<QueueProfile> {
    let mut items = if profiles.is_empty() {
        vec![QueueProfile::default()]
    } else {
        profiles.to_vec()
    };
    if !items.iter().any(|profile| profile.id == DEFAULT_QUEUE_ID) {
        items.insert(0, QueueProfile::default());
    }
    // 与 Core 调度器（scheduling.rs:72）一致：数值越大优先级越高。
    items.sort_by_key(|profile| std::cmp::Reverse(profile.priority));
    items
}

pub fn queue_display_name(profile: &QueueProfile) -> &str {
    if profile.id == DEFAULT_QUEUE_ID && profile.name == "默认队列" && crate::language::is_english()
    {
        "Default queue"
    } else {
        &profile.name
    }
}

pub fn queue_option_names(profiles: &[QueueProfile]) -> Vec<SharedString> {
    profiles
        .iter()
        .map(|p| queue_display_name(p).into())
        .collect()
}

pub fn queue_index_for_id(profiles: &[QueueProfile], queue_id: &str) -> i32 {
    let target = if queue_id.trim().is_empty() {
        DEFAULT_QUEUE_ID
    } else {
        queue_id.trim()
    };
    profiles
        .iter()
        .position(|p| p.id == target)
        .or_else(|| profiles.iter().position(|p| p.id == DEFAULT_QUEUE_ID))
        .unwrap_or(0) as i32
}

pub fn queue_id_at(profiles: &[QueueProfile], index: i32) -> String {
    profiles
        .get(index.max(0) as usize)
        .map(|p| p.id.clone())
        .unwrap_or_else(|| DEFAULT_QUEUE_ID.to_string())
}

pub fn parse_active_days(text: &str) -> Result<[bool; 7], String> {
    if text.trim().is_empty() {
        return Err(tr!("至少选择一天", "Select at least one day.").into());
    }
    let days = text
        .split(',')
        .map(|s| s.trim().parse::<u8>().ok().filter(|n| (1..=7).contains(n)))
        .collect::<Option<std::collections::BTreeSet<_>>>()
        .ok_or_else(|| {
            tr!(
                "星期应为 1 至 7，以逗号分隔",
                "Enter days from 1 to 7, separated by commas."
            )
            .to_string()
        })?;
    if days.is_empty() {
        return Err(tr!("至少选择一天", "Select at least one day.").into());
    }
    let mut flags = [false; 7];
    for day in days {
        flags[(day - 1) as usize] = true;
    }
    Ok(flags)
}

pub fn format_active_days(flags: &[bool; 7]) -> String {
    flags
        .iter()
        .enumerate()
        .filter(|&(_, &active)| active)
        .map(|(index, _)| (index + 1).to_string())
        .collect::<Vec<_>>()
        .join(",")
}

pub struct QueueEditor {
    pub window: QueueWindow,
    profiles: Vec<QueueProfile>,
    selected: usize,
}

impl QueueEditor {
    pub fn new(
        profiles: Vec<QueueProfile>,
        parent: &WorkbenchWindow,
        assign: bool,
    ) -> Result<Self, slint::PlatformError> {
        let profiles = ordered_profiles(&profiles);
        let window = QueueWindow::new()?;
        crate::native_window::inherit_appearance(&window, parent);
        window.set_can_assign(assign);
        let editor = Self {
            window,
            profiles,
            selected: 0,
        };
        editor.render();
        Ok(editor)
    }

    pub fn select(&mut self, index: usize) -> Result<(), String> {
        self.flush()?;
        if index >= self.profiles.len() {
            return Err(tr!("队列不存在", "Queue not found").into());
        }
        self.selected = index;
        self.render();
        Ok(())
    }

    pub fn edit(&mut self, action: &str) -> Result<(), String> {
        if action == "close" {
            let _ = self.window.hide();
            return Ok(());
        }
        self.flush()?;
        match action {
            "add" => {
                if self.profiles.len() >= 32 {
                    return Err(tr!("最多 32 个队列", "You can create up to 32 queues.").into());
                }
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                let next_slot = self.profiles.len() + 1;
                let number = (1..=next_slot)
                    .find(|n| {
                        !self.profiles.iter().any(|profile| {
                            profile.name == tr_format!("新队列 {n}", "New queue {n}")
                        })
                    })
                    .unwrap_or(next_slot);
                let pos = self
                    .profiles
                    .iter()
                    .rposition(|profile| profile.priority >= 0)
                    .map_or(0, |index| index + 1);
                self.profiles.insert(
                    pos,
                    QueueProfile {
                        id: format!("queue-{nonce:x}"),
                        name: tr_format!("新队列 {number}", "New queue {number}"),
                        ..Default::default()
                    },
                );
                self.selected = pos;
            }
            "remove" if self.profiles.len() > 1 && self.profiles[self.selected].id != "default" => {
                self.profiles.remove(self.selected);
                self.selected = self.selected.min(self.profiles.len() - 1);
            }
            "up" | "down" => {
                let next = if action == "up" {
                    self.selected.saturating_sub(1)
                } else {
                    (self.selected + 1).min(self.profiles.len() - 1)
                };
                if next != self.selected {
                    let current_priority = self.profiles[self.selected].priority;
                    let neighbor_priority = self.profiles[next].priority;
                    let violates_order = if action == "up" {
                        current_priority < neighbor_priority
                    } else {
                        current_priority > neighbor_priority
                    };
                    self.profiles.swap(self.selected, next);
                    if violates_order {
                        // 仅当换位会违背内核降序优先级规则时同步交换优先级，保留用户手改的更高或更低优先级。
                        self.profiles[next].priority = neighbor_priority;
                        self.profiles[self.selected].priority = current_priority;
                    }
                    self.selected = next;
                }
            }
            _ => {}
        }
        self.render();
        Ok(())
    }

    pub fn toggle_day(&mut self, day: i32) {
        if !(1..=7).contains(&day) {
            return;
        }
        let mut flags = [false; 7];
        let current = self.window.get_active_day_flags();
        for (index, slot) in flags.iter_mut().enumerate() {
            *slot = current.row_data(index).unwrap_or(false);
        }
        let slot = (day - 1) as usize;
        flags[slot] = !flags[slot];
        self.window
            .set_active_day_flags(ModelRc::new(VecModel::from(flags.to_vec())));
        self.window
            .set_active_days(format_active_days(&flags).into());
        self.window.set_status("".into());
    }

    pub fn values(&mut self) -> Result<(Vec<QueueProfile>, String), String> {
        self.flush()?;
        let mut names = std::collections::HashSet::new();
        if self
            .profiles
            .iter()
            .any(|p| !names.insert(p.name.to_lowercase()))
        {
            return Err(tr!("队列名称不能重复", "A queue with this name already exists.").into());
        }
        Ok((
            self.profiles.clone(),
            self.profiles[self.selected].id.clone(),
        ))
    }

    pub fn receive_saved_profiles(&mut self, profiles: Vec<QueueProfile>) {
        let previous_id = self.profiles.get(self.selected).map(|p| p.id.clone());
        self.profiles = ordered_profiles(&profiles);
        if let Some(id) = previous_id {
            if let Some(pos) = self.profiles.iter().position(|p| p.id == id) {
                self.selected = pos;
            } else {
                self.selected = self.selected.min(self.profiles.len() - 1);
            }
        } else {
            self.selected = self.selected.min(self.profiles.len() - 1);
        }
        self.render();
    }

    fn flush(&mut self) -> Result<(), String> {
        let w = &self.window;
        let name = w.get_queue_name().trim().to_owned();
        if name.is_empty() || name.chars().count() > 40 {
            return Err(tr!(
                "队列名称应为 1 至 40 个字符",
                "Enter a queue name between 1 and 40 characters."
            )
            .into());
        }
        let priority = w
            .get_priority()
            .parse::<i32>()
            .ok()
            .filter(|n| (-100..=100).contains(n))
            .ok_or(tr!(
                "优先级应为 -100 至 100",
                "Priority must be between -100 and 100."
            ))?;
        let max_active = w
            .get_max_active()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=64).contains(n))
            .ok_or(tr!(
                "最大活动任务应为 1 至 64",
                "Active tasks must be between 1 and 64."
            ))?;
        let speed_limit_kib = w
            .get_speed_limit()
            .parse::<u64>()
            .ok()
            .filter(|n| *n <= 1_048_576)
            .ok_or(tr!(
                "限速应为 0 至 1048576 KiB/s",
                "Speed limit must be between 0 and 1048576 KiB/s."
            ))?;
        for time in [w.get_start_time(), w.get_stop_time()] {
            if !crate::settings_editor::valid_clock(&time) {
                return Err(tr!(
                    "请输入有效的 HH:mm 时间",
                    "Enter a valid time in HH:mm format."
                )
                .into());
            }
        }
        let day_flags = parse_active_days(&w.get_active_days())?;
        let profile = &mut self.profiles[self.selected];
        // Compare with the displayed label so changing UI language never renames a saved queue.
        if w.get_profiles()
            .row_data(self.selected)
            .is_none_or(|label| label.as_str() != name)
        {
            profile.name = name;
        }
        profile.priority = priority;
        profile.max_active = max_active;
        profile.speed_limit_kib = speed_limit_kib;
        profile.enabled = w.get_queue_enabled();
        profile.schedule_enabled = w.get_schedule_enabled();
        profile.start_time = w.get_start_time().into();
        profile.stop_time = w.get_stop_time().into();
        profile.active_days = format_active_days(&day_flags);
        // Queues store "" for no action; the combo hands back its label.
        profile.completion_action = match PowerAction::from_label(&w.get_completion_action()) {
            Some(PowerAction::None) | None => "",
            Some(action) => action.code(),
        }
        .into();
        Ok(())
    }

    fn render(&self) {
        let w = &self.window;
        let p = &self.profiles[self.selected];
        w.set_profiles(ModelRc::new(VecModel::from(queue_option_names(
            &self.profiles,
        ))));
        w.set_selected(self.selected as i32);
        w.set_queue_name(queue_display_name(p).into());
        w.set_priority(p.priority.to_string().into());
        w.set_max_active(p.max_active.to_string().into());
        w.set_speed_limit(p.speed_limit_kib.to_string().into());
        w.set_queue_enabled(p.enabled);
        w.set_schedule_enabled(p.schedule_enabled);
        w.set_start_time(p.start_time.clone().into());
        w.set_stop_time(p.stop_time.clone().into());
        let day_flags = parse_active_days(&p.active_days).unwrap_or([true; 7]);
        w.set_active_days(format_active_days(&day_flags).into());
        w.set_active_day_flags(ModelRc::new(VecModel::from(day_flags.to_vec())));
        w.set_completion_action(
            PowerAction::parse(&p.completion_action)
                .unwrap_or(PowerAction::None)
                .label()
                .into(),
        );
        w.set_can_remove(self.profiles.len() > 1 && p.id != "default");
        w.set_status("".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekday_pill_helpers_roundtrip_wire_format_and_reject_invalid_values() {
        assert_eq!(parse_active_days("1,2,3,4,5,6,7").unwrap(), [true; 7]);
        let weekdays = parse_active_days("5, 1, 3, 1").unwrap();
        assert_eq!(weekdays, [true, false, true, false, true, false, false]);
        assert_eq!(format_active_days(&weekdays), "1,3,5");
        assert!(parse_active_days("").is_err());
        assert!(parse_active_days("0,8").is_err());
        assert!(parse_active_days("mon").is_err());
    }

    #[test]
    fn queue_editor_weekday_pills_sync_wire_format_and_validate_empty_selection() {
        crate::offscreen::OffscreenPlatform::init_test();
        let parent = WorkbenchWindow::new().unwrap();
        let mut editor = QueueEditor::new(
            vec![QueueProfile {
                active_days: "1,3,5".into(),
                ..Default::default()
            }],
            &parent,
            false,
        )
        .unwrap();
        assert_eq!(editor.window.get_active_days().as_str(), "1,3,5");
        assert_eq!(
            editor
                .window
                .get_active_day_flags()
                .iter()
                .collect::<Vec<_>>(),
            vec![true, false, true, false, true, false, false]
        );

        // Toggle Sunday (7) on and Wednesday (3) off.
        editor.toggle_day(7);
        editor.toggle_day(3);
        assert_eq!(editor.window.get_active_days().as_str(), "1,5,7");
        let (profiles, _) = editor.values().unwrap();
        assert_eq!(profiles[0].active_days, "1,5,7");

        // Unchecking all remaining days is rejected with a clear validation error.
        editor.toggle_day(1);
        editor.toggle_day(5);
        editor.toggle_day(7);
        assert_eq!(editor.window.get_active_days().as_str(), "");
        assert_eq!(editor.values().unwrap_err(), "至少选择一天");
    }

    #[test]
    fn focused_weekday_cannot_change_while_queue_is_saving() {
        use slint::platform::{Key, WindowEvent};
        use std::{cell::RefCell, rc::Rc};

        crate::offscreen::OffscreenPlatform::init_test();
        let window = QueueWindow::new().unwrap();
        window.global::<crate::Tokens>().set_reduce_motion(true);
        window.set_profiles(slint::ModelRc::new(slint::VecModel::from(vec![
            "默认队列".into()
        ])));
        let days = Rc::new(RefCell::new(Vec::new()));
        window.on_toggle_day({
            let days = days.clone();
            move |day| days.borrow_mut().push(day)
        });
        window.show().unwrap();
        window
            .window()
            .dispatch_event(WindowEvent::WindowActiveChanged(true));
        window.window().dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(780., 900.),
        });
        slint::platform::update_timers_and_animations();
        let press = |text: slint::SharedString| {
            window
                .window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            window
                .window()
                .dispatch_event(WindowEvent::KeyReleased { text });
        };
        for _ in 0..30 {
            press(Key::Tab.into());
            press(" ".into());
            if !days.borrow().is_empty() {
                break;
            }
        }
        assert_eq!(*days.borrow(), [1], "Tab must reach Monday");
        press(Key::Return.into());
        assert_eq!(*days.borrow(), [1, 1]);
        window.set_busy(true);
        press(" ".into());
        press(Key::Return.into());
        assert_eq!(
            *days.borrow(),
            [1, 1],
            "saving must block focused weekday toggles"
        );
        window.hide().unwrap();
    }

    #[test]
    fn queue_picker_helpers_order_by_priority_and_map_names_to_ids() {
        let profiles = ordered_profiles(&[
            QueueProfile {
                id: "night".into(),
                name: "夜间限速".into(),
                priority: -5,
                ..Default::default()
            },
            QueueProfile {
                id: "high".into(),
                name: "高速优先".into(),
                priority: 10,
                ..Default::default()
            },
            QueueProfile::default(),
        ]);
        assert_eq!(
            queue_option_names(&profiles)
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>(),
            vec!["高速优先", "默认队列", "夜间限速"]
        );
        assert_eq!(queue_index_for_id(&profiles, "default"), 1);
        assert_eq!(queue_index_for_id(&profiles, ""), 1);
        assert_eq!(queue_index_for_id(&profiles, "night"), 2);
        assert_eq!(queue_index_for_id(&profiles, "unknown"), 1);
        assert_eq!(queue_id_at(&profiles, 0), "high");
        assert_eq!(queue_id_at(&profiles, 1), "default");
        assert_eq!(queue_id_at(&profiles, 99), "default");
    }

    #[test]
    fn receive_saved_profiles_preserves_selected_queue_by_id_and_clamps_removed_selection() {
        crate::offscreen::OffscreenPlatform::init_test();
        let parent = WorkbenchWindow::new().unwrap();
        let mut editor = QueueEditor::new(
            vec![
                QueueProfile::default(),
                QueueProfile {
                    id: "vip".into(),
                    name: "高速优先".into(),
                    priority: 5,
                    ..Default::default()
                },
            ],
            &parent,
            false,
        )
        .unwrap();
        // Descending priority places "高速优先" (5) before "默认队列" (0).
        assert_eq!(editor.window.get_queue_name().as_str(), "高速优先");

        // Moving "高速优先" down swaps priority with "默认队列" so the new order survives ordered_profiles.
        editor.edit("down").unwrap();
        let (reordered, selected_id) = editor.values().unwrap();
        assert_eq!(selected_id, "vip");
        let sorted = ordered_profiles(&reordered);
        assert_eq!(sorted[0].id, "default");
        assert_eq!(sorted[1].id, "vip");
        assert!(sorted[0].priority > sorted[1].priority);

        // Reordered / canonicalized profiles from Core preserve selection by queue ID.
        editor.receive_saved_profiles(vec![
            QueueProfile {
                id: "vip".into(),
                name: "极速通道".into(),
                priority: 10,
                max_active: 8,
                ..Default::default()
            },
            QueueProfile::default(),
        ]);
        assert_eq!(editor.window.get_selected(), 0);
        assert_eq!(editor.window.get_queue_name().as_str(), "极速通道");
        assert_eq!(editor.window.get_max_active().as_str(), "8");

        // Select index 1, then receive a single-profile list: selection clamps cleanly to 0.
        editor.select(1).unwrap();
        editor.receive_saved_profiles(Vec::new());
        assert_eq!(editor.window.get_selected(), 0);
        assert_eq!(editor.window.get_queue_name().as_str(), "默认队列");
    }

    #[test]
    fn queue_editor_add_and_move_preserve_descending_order_without_demoting_priorities() {
        crate::offscreen::OffscreenPlatform::init_test();
        let parent = WorkbenchWindow::new().unwrap();
        let mut editor = QueueEditor::new(
            vec![
                QueueProfile {
                    id: "vip".into(),
                    name: "高速优先".into(),
                    priority: 5,
                    ..Default::default()
                },
                QueueProfile::default(),
                QueueProfile {
                    id: "night".into(),
                    name: "夜间队列".into(),
                    priority: -5,
                    ..Default::default()
                },
            ],
            &parent,
            false,
        )
        .unwrap();

        // Adding a new priority-0 queue inserts before negative-priority queues.
        editor.edit("add").unwrap();
        assert_eq!(editor.selected, 2);
        assert_eq!(editor.profiles[2].priority, 0);
        assert_eq!(editor.profiles[3].id, "night");

        // Moving the new queue up past default (priority 0) keeps priority 0;
        // moving past vip (priority 5) swaps priorities so descending order survives save.
        editor.edit("up").unwrap();
        assert_eq!(editor.selected, 1);
        assert_eq!(editor.profiles[1].priority, 0);
        editor.edit("up").unwrap();
        assert_eq!(editor.selected, 0);
        assert_eq!(editor.profiles[0].priority, 5);
        assert_eq!(editor.profiles[1].id, "vip");
        assert_eq!(editor.profiles[1].priority, 0);

        // Manually raising "night" priority to 10 and moving up must NOT demote it back to 0.
        editor.select(3).unwrap();
        editor.window.set_priority("10".into());
        editor.edit("up").unwrap();
        assert_eq!(editor.selected, 2);
        assert_eq!(editor.profiles[2].id, "night");
        assert_eq!(editor.profiles[2].priority, 10);
        editor.edit("up").unwrap();
        assert_eq!(editor.selected, 1);
        assert_eq!(editor.profiles[1].priority, 10);
        editor.edit("up").unwrap();
        assert_eq!(editor.selected, 0);
        assert_eq!(editor.profiles[0].priority, 10);
    }
}
