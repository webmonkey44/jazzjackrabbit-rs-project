// Example mod. Hooks: on_start(), on_frame(n), on_level(world, level).
// API: get(name)/set(name, v) for named game variables, peek/poke8/16/32(dgroup_offset), log(text).

fn on_level(world, level) {
    log(`entering world ${world} level ${level}`);
}

fn on_frame(n) {
    if get("level_time") < 300 {
        set("level_time", 599);
    }
}
