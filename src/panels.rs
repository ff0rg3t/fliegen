//! Publish workspace and window state to Wayland panels without polling IPC.
use super::*;
use smithay::reexports::wayland_server::{
    DataInit, Dispatch, GlobalDispatch, New, protocol::wl_output::WlOutput,
};
use std::collections::HashMap;
use wayland_protocols::ext::workspace::v1::server::{
    ext_workspace_group_handle_v1::{self as wg, ExtWorkspaceGroupHandleV1 as Group},
    ext_workspace_handle_v1::{self as ws, ExtWorkspaceHandleV1 as Workspace},
    ext_workspace_manager_v1::{self as wm, ExtWorkspaceManagerV1 as Manager},
};
use wayland_protocols_wlr::foreign_toplevel::v1::server::{
    zwlr_foreign_toplevel_handle_v1::{self as ft, ZwlrForeignToplevelHandleV1 as Task},
    zwlr_foreign_toplevel_manager_v1::{self as fm, ZwlrForeignToplevelManagerV1 as TaskManager},
};
#[derive(Default)]
pub struct Panels {
    desktops: Vec<Desktops>,
    lists: Vec<List>,
    pub changed: bool,
}
struct Desktops {
    manager: Manager,
    group: Group,
    handles: Vec<Workspace>,
    active: u8,
    requested: Option<u8>,
}
struct List {
    manager: TaskManager,
    tasks: HashMap<u64, (Task, Details)>,
}
#[derive(Default, PartialEq, Clone)]
struct Details {
    title: String,
    app_id: String,
    flags: Vec<u8>,
    visible: bool,
}
impl Panels {
    pub fn install(dh: &DisplayHandle) -> Self {
        dh.create_global::<App, Manager, _>(1, ());
        dh.create_global::<App, TaskManager, _>(3, ());
        Self::default()
    }
    pub fn bound(&self, output: WlOutput) {
        for d in &self.desktops {
            if d.group.is_alive() && d.group.client() == output.client() {
                d.group.output_enter(&output);
                d.manager.done();
            }
        }
        for list in &self.lists {
            if list.manager.client() == output.client() {
                for (handle, state) in list.tasks.values() {
                    if state.visible && handle.is_alive() {
                        handle.output_enter(&output);
                        handle.done();
                    }
                }
            }
        }
    }
    pub fn update(
        &mut self,
        views: &[View],
        nav: &navigation::Navigation,
        outputs: &[Output],
        dh: &DisplayHandle,
    ) {
        self.desktops.retain(|d| d.manager.is_alive());
        self.lists.retain(|l| l.manager.is_alive());
        if !std::mem::take(&mut self.changed) {
            return;
        }
        for d in &mut self.desktops {
            if d.active != nav.workspace {
                for (i, h) in d.handles.iter().enumerate() {
                    if h.is_alive() {
                        h.state(if i + 1 == nav.workspace as usize {
                            ws::State::Active
                        } else {
                            ws::State::empty()
                        });
                    }
                }
                d.active = nav.workspace;
                d.manager.done();
            }
        }
        if self.lists.is_empty() {
            return;
        }
        let mut current = HashMap::new();
        for v in views
            .iter()
            .chain(nav.hidden.values().flat_map(|(vs, _)| vs))
        {
            let (title, app_id) = if let Some(t) = v.win.toplevel() {
                smithay::wayland::compositor::with_states(t.wl_surface(), |states| {
                    let data = states
                        .data_map
                        .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                        .unwrap()
                        .lock()
                        .unwrap();
                    (
                        data.title.clone().unwrap_or_default(),
                        data.app_id.clone().unwrap_or_default(),
                    )
                })
            } else if let Some(x) = v.win.x11_surface() {
                if x.is_override_redirect() {
                    continue;
                }
                (x.title(), x.class())
            } else {
                continue;
            };
            let mut flags = Vec::new();
            if views.last().is_some_and(|last| last.id == v.id) {
                flags.extend((ft::State::Activated as u32).to_ne_bytes());
            }
            if nav.fullscreen() == Some(v.id) {
                flags.extend((ft::State::Fullscreen as u32).to_ne_bytes());
            }
            if v.column.and_then(|c| nav.widths.get(&c)) == Some(&1.) {
                flags.extend((ft::State::Maximized as u32).to_ne_bytes());
            }
            current.insert(
                v.id,
                Details {
                    title,
                    app_id,
                    flags,
                    visible: views.iter().any(|w| w.id == v.id),
                },
            );
        }
        for list in &mut self.lists {
            let Some(client) = list.manager.client() else {
                continue;
            };
            list.tasks.retain(|id, (handle, _)| {
                if !current.contains_key(id) {
                    if handle.is_alive() {
                        handle.closed();
                    }
                    false
                } else {
                    true
                }
            });
            for (&id, state) in &current {
                let (task, old) = match list.tasks.entry(id) {
                    std::collections::hash_map::Entry::Occupied(e) => {
                        if !e.get().0.is_alive() || &e.get().1 == state {
                            continue;
                        }
                        e.into_mut()
                    }
                    std::collections::hash_map::Entry::Vacant(e) => {
                        let Ok(h) =
                            client.create_resource::<Task, _, App>(dh, list.manager.version(), id)
                        else {
                            continue;
                        };
                        list.manager.toplevel(&h);
                        e.insert((h, Details::default()))
                    }
                };
                task.title(state.title.replace('\0', ""));
                task.app_id(state.app_id.replace('\0', ""));
                if old.visible != state.visible {
                    for output in outputs.iter().flat_map(|o| o.client_outputs(&client)) {
                        if state.visible {
                            task.output_enter(&output)
                        } else {
                            task.output_leave(&output)
                        }
                    }
                }
                let mut flags = state.flags.clone();
                if task.version() < 2 {
                    flags = flags
                        .chunks_exact(4)
                        .filter(|b| *b != (ft::State::Fullscreen as u32).to_ne_bytes())
                        .flatten()
                        .copied()
                        .collect();
                }
                task.state(flags);
                task.done();
                *old = state.clone();
            }
        }
    }
}
impl GlobalDispatch<Manager, ()> for App {
    fn bind(
        app: &mut Self,
        dh: &DisplayHandle,
        client: &Client,
        new: New<Manager>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        let manager = init.init(new, ());
        let Ok(group) = client.create_resource::<Group, _, App>(dh, 1, ()) else {
            return;
        };
        manager.workspace_group(&group);
        group.capabilities(wg::GroupCapabilities::empty());
        for output in app.outputs.iter().flat_map(|o| o.client_outputs(client)) {
            group.output_enter(&output);
        }
        let mut handles = vec![];
        for n in 1..=9u8 {
            let Ok(h) = client.create_resource::<Workspace, _, App>(dh, 1, (manager.clone(), n))
            else {
                return;
            };
            manager.workspace(&h);
            h.id(format!("fliegen-{n}"));
            h.name(n.to_string());
            h.coordinates([u32::from(n - 1).to_ne_bytes(), 0u32.to_ne_bytes()].concat());
            h.capabilities(ws::WorkspaceCapabilities::Activate);
            h.state(if n == app.nav.workspace {
                ws::State::Active
            } else {
                ws::State::empty()
            });
            group.workspace_enter(&h);
            handles.push(h);
        }
        manager.done();
        app.panels.desktops.push(Desktops {
            manager,
            group,
            handles,
            active: app.nav.workspace,
            requested: None,
        });
    }
}
impl Dispatch<Manager, ()> for App {
    fn request(
        app: &mut Self,
        _: &Client,
        m: &Manager,
        req: wm::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match req {
            wm::Request::Stop => {
                app.panels.desktops.retain(|d| &d.manager != m);
                m.finished();
            }
            wm::Request::Commit => {
                if let Some(n) = app
                    .panels
                    .desktops
                    .iter_mut()
                    .find(|d| &d.manager == m)
                    .and_then(|d| d.requested.take())
                {
                    app.action(&format!("workspace-{n}"));
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<Group, ()> for App {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &Group,
        _: wg::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}
impl Dispatch<Workspace, (Manager, u8)> for App {
    fn request(
        app: &mut Self,
        _: &Client,
        _: &Workspace,
        req: ws::Request,
        (manager, n): &(Manager, u8),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if matches!(req, ws::Request::Activate)
            && let Some(d) = app
                .panels
                .desktops
                .iter_mut()
                .find(|d| &d.manager == manager)
        {
            d.requested = Some(*n);
        }
    }
}
impl GlobalDispatch<TaskManager, ()> for App {
    fn bind(
        app: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        new: New<TaskManager>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        app.panels.lists.push(List {
            manager: init.init(new, ()),
            tasks: HashMap::new(),
        });
        app.panels.changed = true;
    }
}
impl Dispatch<TaskManager, ()> for App {
    fn request(
        app: &mut Self,
        _: &Client,
        m: &TaskManager,
        _: fm::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        app.panels.lists.retain(|l| &l.manager != m);
        m.finished();
    }
}
impl Dispatch<Task, u64> for App {
    fn request(
        app: &mut Self,
        _: &Client,
        _: &Task,
        req: ft::Request,
        id: &u64,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let action = match req {
            ft::Request::Activate { ref seat } if app.seat.owns(seat) => "activate",
            ft::Request::Close => "close",
            ft::Request::SetFullscreen { .. } if app.nav.fullscreen() != Some(*id) => "fullscreen",
            ft::Request::UnsetFullscreen if app.nav.fullscreen() == Some(*id) => "fullscreen",
            ft::Request::SetMaximized | ft::Request::UnsetMaximized => "maximize",
            _ => return,
        };
        if let Some((&n, _)) = app
            .nav
            .hidden
            .iter()
            .find(|(_, (views, _))| views.iter().any(|v| v.id == *id))
        {
            app.action(&format!("workspace-{n}"));
        }
        let Some(i) = app.views.iter().position(|v| v.id == *id) else {
            return;
        };
        if action == "maximize" {
            let maximized = app.views[i].column.and_then(|c| app.nav.widths.get(&c)) == Some(&1.);
            if maximized == matches!(req, ft::Request::SetMaximized) {
                return;
            }
        }
        app.focus(i);
        if action == "activate" {
            app.reveal(false)
        } else {
            app.action(action);
        }
    }
}
