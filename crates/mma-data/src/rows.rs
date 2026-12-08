//! Column lists and row mappers.
//!
//! Each `*_COLUMNS` constant sits next to the mapper that reads it, so the
//! `SELECT` order and the column indices can never drift apart.

use rusqlite::Row;

use crate::schema::{Event, Fight, Fighter, RoundStat};

pub(crate) const FIGHTER_COLUMNS: &str = "fighter_id, name, nickname, nationality, height_in, \
    weight_lbs, reach_in, stance, date_of_birth, wins, losses, draws, no_contests, \
    was_champion, championship_bouts_won, slpm, str_acc, sapm, str_def, td_avg, \
    td_acc, td_def, sub_avg";

pub(crate) fn fighter(row: &Row) -> rusqlite::Result<Fighter> {
    Ok(Fighter {
        fighter_id: row.get(0)?,
        name: row.get(1)?,
        nickname: row.get(2)?,
        nationality: row.get(3)?,
        height_in: row.get(4)?,
        weight_lbs: row.get(5)?,
        reach_in: row.get(6)?,
        stance: row.get(7)?,
        date_of_birth: row.get(8)?,
        wins: row.get(9)?,
        losses: row.get(10)?,
        draws: row.get(11)?,
        no_contests: row.get(12)?,
        was_champion: row.get(13)?,
        championship_bouts_won: row.get(14)?,
        slpm: row.get(15)?,
        str_acc: row.get(16)?,
        sapm: row.get(17)?,
        str_def: row.get(18)?,
        td_avg: row.get(19)?,
        td_acc: row.get(20)?,
        td_def: row.get(21)?,
        sub_avg: row.get(22)?,
    })
}

pub(crate) const EVENT_COLUMNS: &str = "event_id, title, date, location";

pub(crate) fn event(row: &Row) -> rusqlite::Result<Event> {
    Ok(Event {
        event_id: row.get(0)?,
        title: row.get(1)?,
        date: row.get(2)?,
        location: row.get(3)?,
    })
}

pub(crate) const FIGHT_COLUMNS: &str = "fight_id, event_id, event_name, date, winner_name, \
    loser_name, weight_class, title_bout, method, round_ended, time_ended, referee";

pub(crate) fn fight(row: &Row) -> rusqlite::Result<Fight> {
    Ok(Fight {
        fight_id: row.get(0)?,
        event_id: row.get(1)?,
        event_name: row.get(2)?,
        date: row.get(3)?,
        winner_name: row.get(4)?,
        loser_name: row.get(5)?,
        weight_class: row.get(6)?,
        title_bout: row.get(7)?,
        method: row.get(8)?,
        round_ended: row.get(9)?,
        time_ended: row.get(10)?,
        referee: row.get(11)?,
    })
}

pub(crate) const ROUND_STAT_COLUMNS: &str = "round_stat_id, fight_id, fighter_name, result, \
    round_number, knockdowns, sub_attempts, reversals, control_time, \
    td_landed, td_attempted, td_pct, \
    sig_str_landed, sig_str_attempted, sig_str_pct, \
    total_str_landed, total_str_attempted, total_str_pct, \
    head_landed, head_attempted, head_pct, \
    body_landed, body_attempted, body_pct, \
    leg_landed, leg_attempted, leg_pct, \
    distance_landed, distance_attempted, distance_pct, \
    clinch_landed, clinch_attempted, clinch_pct, \
    ground_landed, ground_attempted, ground_pct";

pub(crate) fn round_stat(row: &Row) -> rusqlite::Result<RoundStat> {
    Ok(RoundStat {
        round_stat_id: row.get(0)?,
        fight_id: row.get(1)?,
        fighter_name: row.get(2)?,
        result: row.get(3)?,
        round_number: row.get(4)?,
        knockdowns: row.get(5)?,
        sub_attempts: row.get(6)?,
        reversals: row.get(7)?,
        control_time: row.get(8)?,
        td_landed: row.get(9)?,
        td_attempted: row.get(10)?,
        td_pct: row.get(11)?,
        sig_str_landed: row.get(12)?,
        sig_str_attempted: row.get(13)?,
        sig_str_pct: row.get(14)?,
        total_str_landed: row.get(15)?,
        total_str_attempted: row.get(16)?,
        total_str_pct: row.get(17)?,
        head_landed: row.get(18)?,
        head_attempted: row.get(19)?,
        head_pct: row.get(20)?,
        body_landed: row.get(21)?,
        body_attempted: row.get(22)?,
        body_pct: row.get(23)?,
        leg_landed: row.get(24)?,
        leg_attempted: row.get(25)?,
        leg_pct: row.get(26)?,
        distance_landed: row.get(27)?,
        distance_attempted: row.get(28)?,
        distance_pct: row.get(29)?,
        clinch_landed: row.get(30)?,
        clinch_attempted: row.get(31)?,
        clinch_pct: row.get(32)?,
        ground_landed: row.get(33)?,
        ground_attempted: row.get(34)?,
        ground_pct: row.get(35)?,
    })
}
