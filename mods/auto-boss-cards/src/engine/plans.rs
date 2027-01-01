//! What a plan is made from, and the plans already made.
use super::{
    catalog::{Catalog, Limits, Npc},
    config::Mode,
    damage::Model,
    planner::{self, Owned, Plan, Selected},
};
use anyhow::Result;
use std::{
    collections::VecDeque,
    sync::{atomic::AtomicBool, Arc},
};

/// Plans made ahead for one state of the player. Half of what is kept.
pub(super) const KINDS: usize = KEPT / 2;
const KEPT: usize = 32;

/// Everything a plan depends on, apart from the game data.
#[derive(PartialEq)]
pub(super) struct Request {
    pub npc: Npc,
    pub model: Model,
    pub mode: Mode,
    pub limits: Limits,
    pub manage_cards: bool,
    pub equipped: Selected,
    pub active: Selected,
    pub owned: Owned,
}

impl Request {
    pub fn plan(&self, catalog: &Catalog, stop: &AtomicBool) -> Result<Plan> {
        let input = planner::Input {
            catalog,
            owned: &self.owned,
            equipped: &self.equipped,
            active: &self.active,
            limits: self.limits,
            mode: &self.mode,
            npc: &self.npc,
            species: true,
            manage_cards: self.manage_cards,
            manage: true,
            model: Some(&self.model),
        };
        planner::plan_until(input, stop)
    }
}

#[derive(Default)]
pub(super) struct Plans(VecDeque<(Arc<Catalog>, Arc<Request>, Plan)>);

impl Plans {
    pub fn get(&self, catalog: &Arc<Catalog>, request: &Request) -> Option<&Plan> {
        self.0
            .iter()
            .find(|(from, made_for, _)| Arc::ptr_eq(from, catalog) && **made_for == *request)
            .map(|(_, _, plan)| plan)
    }
    pub fn keep(&mut self, catalog: Arc<Catalog>, request: Arc<Request>, plan: Plan) {
        if self.get(&catalog, &request).is_some() {
            return;
        }
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back((catalog, request, plan));
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.len()
    }
}
