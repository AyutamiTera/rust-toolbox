use super::*;

const PET_IDS: std::ops::RangeInclusive<u64> = 960500..=960539;
const POLL_MS: f64 = 100.0;

#[derive(Default)]
pub(super) struct Batch {
    // Item ID, total across stacks before sending, and request time.
    pending: Option<(u64, u64, u64)>,
    pub wait_gacha: bool,
}

impl Boxes {
    fn pet_item(&self) -> Option<(u64, u64)> {
        self.model
            .inventory
            .bag_or_pocket_items()
            .into_iter()
            .filter_map(|item| {
                let item = item.lock().unwrap();
                let id = item.fields.get("id")?.as_u64()?;
                if !PET_IDS.contains(&id) || item.fields.get("amount")?.as_u64()? == 0 {
                    return None;
                }
                Some((id, item.fields.get("dbid")?.as_u64()?))
            })
            .min()
    }

    pub(super) fn toggle_pet(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        let (running, busy, located) = {
            let s = self.state.lock().unwrap();
            (
                s.pet.is_some(),
                s.enabled || s.scanning,
                s.location.is_some(),
            )
        };
        if running {
            return self.stop(dispatch);
        }
        if busy {
            return self.message(dispatch, "Stop the current box opener with !box first.");
        }
        if self.pet_item().is_none() {
            return self.message(dispatch, "No pet boxes in your bag or pockets.");
        }
        if !located {
            return self.message(dispatch, "Move your character, then try !pet box again.");
        }
        if let Err(error) = self.load(dispatch) {
            for hook in self.state.lock().unwrap().hooks.drain(..) {
                dispatch.unhook(hook);
            }
            return Err(error);
        }
        {
            let mut s = self.state.lock().unwrap();
            s.enabled = true;
            s.pet = Some(Batch::default());
            s.started = Some((self.clock)());
        }
        self.message(dispatch, "Opening pet boxes. Type !pet box again to stop.")?;
        self.open(dispatch)
    }

    pub(super) fn start_pet_gacha(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        let contract = {
            let mut s = self.state.lock().unwrap();
            let batch = s.pet.as_mut().context("Pet box opener stopped")?;
            batch.pending.as_mut().context("No pending pet box")?.2 = (self.clock)();
            batch.wait_gacha = true;
            s.contract.clone()
        };
        packet::send(
            dispatch,
            "C_GACHA_TRY",
            if self.major >= 99 { 2 } else { 1 },
            json!({"id":contract,"amount":1}),
        )?;
        self.schedule(POLL_MS)
    }

    pub(super) fn open_pet(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        let now = (self.clock)();
        let (pending, waiting, gacha, contract, delay, location) = {
            let s = self.state.lock().unwrap();
            let b = s.pet.as_ref().unwrap();
            (
                b.pending,
                b.wait_gacha,
                s.gacha,
                s.contract.clone(),
                if s.use_delay { s.delay as u64 } else { 0 },
                s.location.clone(),
            )
        };
        if let Some((id, before, sent)) = pending {
            let elapsed = now.saturating_sub(sent);
            if waiting || self.model.inventory.total(Container::BagOrPockets, &[id])? >= before {
                if elapsed >= 10000 {
                    self.message(
                        dispatch,
                        &format!("No confirmation for pet box {id}. Stopping."),
                    )?;
                    return self.stop(dispatch);
                }
                return self.schedule(POLL_MS);
            }
            if elapsed < delay {
                return self.schedule((delay - elapsed) as f64);
            }
            let mut s = self.state.lock().unwrap();
            s.opened += 1;
            s.pet.as_mut().unwrap().pending = None;
        }
        let Some((id, dbid)) = self.pet_item() else {
            return self.stop(dispatch);
        };
        if gacha && pending.is_some_and(|(last, _, _)| last != id) {
            // A gacha contract can only be used for the selected box.
            packet::send(dispatch, "C_GACHA_CANCEL", 1, json!({"id":contract}))?;
            let mut s = self.state.lock().unwrap();
            s.gacha = false;
            s.contract = json!(0);
            drop(s);
            return self.schedule(POLL_MS);
        }
        let total = self.model.inventory.total(Container::BagOrPockets, &[id])?;
        if total == 0 {
            return self.stop(dispatch);
        }
        {
            let mut s = self.state.lock().unwrap();
            let batch = s.pet.as_mut().unwrap();
            batch.pending = Some((id, total, now));
            batch.wait_gacha = gacha;
        }
        if gacha {
            return self.start_pet_gacha(dispatch);
        } else {
            let (loc, w) = location.context("Missing player position")?;
            let mut event = packet::event(
                dispatch,
                "C_USE_ITEM",
                3,
                &json!({
                    "gameId":self.model.me.snapshot()["gameId"],"id":id,"dbid":dbid,"amount":1,"unk4":true
                }),
            )?;
            event.insert("loc".into(), loc.context("Missing location")?);
            event.insert("w".into(), w.context("Missing direction")?);
            dispatch.write_message(true, "C_USE_ITEM", Some(3), &event)?;
        }
        self.schedule(POLL_MS)
    }
}
