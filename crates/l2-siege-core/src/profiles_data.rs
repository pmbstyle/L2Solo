//! Generated typed C4 castle siege profiles & standard layouts (zero JSON).

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point3 {
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct ZoneDef {
    pub point: Point3,
    pub bounds: [f64; 6],
}

#[derive(Clone, Copy, Debug)]
pub struct DefenseZoneDef {
    pub point: Point3,
    pub bounds: [f64; 6],
    pub muster: Point3,
    pub rally: Point3,
    pub flanks: &'static [Point3],
}

#[derive(Clone, Copy, Debug)]
pub struct TowerDef {
    pub id: i32,
    pub point: Point3,
}

#[derive(Clone, Copy, Debug)]
pub struct CrystalRoomDef {
    pub key: i32,
    pub door: i32,
    pub post: Point3,
}

#[derive(Clone, Copy, Debug)]
pub struct GateRouteDef {
    pub door: i32,
    pub outside: Point3,
    pub inside: Option<Point3>,
    pub golem: bool,
    pub bridge_entry: Option<Point3>,
    pub golem_deploy: Option<Point3>,
    pub strike: Option<Point3>,
    pub defense_point: Option<Point3>,
    pub firing_points: &'static [Point3],
    pub counterfire: &'static [Point3],
    pub via: &'static [Point3],
    pub bridge_bypass: &'static [ZoneDef],
    pub defenses: &'static [DefenseZoneDef],
}

#[derive(Clone, Copy, Debug)]
pub struct SiegeStepDef {
    pub phase: &'static str,
    pub artifact: Option<i32>,
    pub zone: Option<ZoneDef>,
    pub entry: Option<Point3>,
    pub tower: Option<TowerDef>,
    pub gate: Option<GateRouteDef>,
    pub anchor: Option<Point3>,
    pub seal: Option<Point3>,
    pub entrances: &'static [Point3],
    pub teleport_approach: Option<Point3>,
}

#[derive(Clone, Copy, Debug)]
pub struct CastleProfileDef {
    pub id: i32,
    pub town: &'static str,
    pub heading: i32,
    pub camp: Point3,
    pub path_max_nodes: Option<i32>,
    pub min_engineers: Option<i32>,
    pub courtyard: Option<ZoneDef>,
    pub outer_tower: Option<TowerDef>,
    pub inner_tower: Option<TowerDef>,
    pub inner: Option<GateRouteDef>,
    pub inner_yard: Option<ZoneDef>,
    pub seal_hall: Option<ZoneDef>,
    pub hall: Option<Point3>,
    pub seal: Option<Point3>,
    pub seal_entrances: &'static [Point3],
    pub teleport_approach: Option<Point3>,
    pub rear_exit: &'static [Point3],
    pub town_waypoints: &'static [Point3],
    pub crystal_rooms: &'static [CrystalRoomDef],
    pub approaches: &'static [GateRouteDef],
    pub steps: &'static [SiegeStepDef],
}

#[derive(Clone, Copy, Debug)]
pub struct StandardLayoutDef {
    pub castle_id: i32,
    pub rotation: i32,
    pub town_waypoints: &'static [Point3],
    pub bridge_bypass: &'static [ZoneDef],
}

pub const STATIC_PROFILES: &[CastleProfileDef] = &[
    CastleProfileDef {
        id: 1,
        town: "gludio_town",
        heading: 49152,
        camp: Point3 {
            loc_x: -16240.0,
            loc_y: 116360.0,
            loc_z: -3144.0,
        },
        path_max_nodes: None,
        min_engineers: None,
        courtyard: Some(ZoneDef {
            point: Point3 {
                loc_x: -18535.0,
                loc_y: 112700.0,
                loc_z: -2768.0,
            },
            bounds: [-19200.0, 111750.0, -2920.0, -17600.0, 113050.0, -2630.0],
        }),
        outer_tower: Some(TowerDef {
            id: 1,
            point: Point3 {
                loc_x: -18169.0,
                loc_y: 112775.0,
                loc_z: -2384.0,
            },
        }),
        inner_tower: Some(TowerDef {
            id: 3,
            point: Point3 {
                loc_x: -18117.0,
                loc_y: 108593.0,
                loc_z: -2352.0,
            },
        }),
        inner: Some(GateRouteDef {
            door: 19210005,
            outside: Point3 {
                loc_x: -18212.0,
                loc_y: 110650.0,
                loc_z: -2520.0,
            },
            inside: Some(Point3 {
                loc_x: -18200.0,
                loc_y: 110285.0,
                loc_z: -2512.0,
            }),
            golem: false,
            bridge_entry: None,
            golem_deploy: None,
            strike: Some(Point3 {
                loc_x: -18179.0,
                loc_y: 110548.0,
                loc_z: -2512.0,
            }),
            defense_point: None,
            firing_points: &[],
            counterfire: &[],
            via: &[],
            bridge_bypass: &[],
            defenses: &[
                DefenseZoneDef {
                    point: Point3 {
                        loc_x: -18110.0,
                        loc_y: 111600.0,
                        loc_z: -2656.0,
                    },
                    bounds: [-18580.0, 111400.0, -2570.0, -17640.0, 111590.0, -2460.0],
                    muster: Point3 {
                        loc_x: -18210.0,
                        loc_y: 111900.0,
                        loc_z: -2728.0,
                    },
                    rally: Point3 {
                        loc_x: -18280.0,
                        loc_y: 111780.0,
                        loc_z: -2704.0,
                    },
                    flanks: &[
                        Point3 {
                            loc_x: -18330.0,
                            loc_y: 111600.0,
                            loc_z: -2664.0,
                        },
                        Point3 {
                            loc_x: -17920.0,
                            loc_y: 111620.0,
                            loc_z: -2656.0,
                        },
                    ],
                },
                DefenseZoneDef {
                    point: Point3 {
                        loc_x: -18180.0,
                        loc_y: 110650.0,
                        loc_z: -2520.0,
                    },
                    bounds: [-18300.0, 110530.0, -2580.0, -17950.0, 110590.0, -2450.0],
                    muster: Point3 {
                        loc_x: -18230.0,
                        loc_y: 111110.0,
                        loc_z: -2568.0,
                    },
                    rally: Point3 {
                        loc_x: -18205.0,
                        loc_y: 110850.0,
                        loc_z: -2568.0,
                    },
                    flanks: &[],
                },
            ],
        }),
        inner_yard: Some(ZoneDef {
            point: Point3 {
                loc_x: -18180.0,
                loc_y: 110200.0,
                loc_z: -2512.0,
            },
            bounds: [-18400.0, 109900.0, -2580.0, -17800.0, 110518.0, -2450.0],
        }),
        seal_hall: Some(ZoneDef {
            point: Point3 {
                loc_x: -18159.0,
                loc_y: 108140.0,
                loc_z: -2568.0,
            },
            bounds: [-18600.0, 107900.0, -2650.0, -17600.0, 108390.0, -2480.0],
        }),
        hall: Some(Point3 {
            loc_x: -18408.0,
            loc_y: 108376.0,
            loc_z: -2576.0,
        }),
        seal: Some(Point3 {
            loc_x: -18108.0,
            loc_y: 108068.0,
            loc_z: -2448.0,
        }),
        seal_entrances: &[
            Point3 {
                loc_x: -18408.0,
                loc_y: 108376.0,
                loc_z: -2576.0,
            },
            Point3 {
                loc_x: -18038.0,
                loc_y: 108478.0,
                loc_z: -2576.0,
            },
        ],
        teleport_approach: Some(Point3 {
            loc_x: -18440.0,
            loc_y: 108904.0,
            loc_z: -2496.0,
        }),
        rear_exit: &[
            Point3 {
                loc_x: -18040.0,
                loc_y: 107064.0,
                loc_z: -2648.0,
            },
            Point3 {
                loc_x: -17976.0,
                loc_y: 106920.0,
                loc_z: -2888.0,
            },
        ],
        town_waypoints: &[],
        crystal_rooms: &[],
        approaches: &[
            GateRouteDef {
                door: 19210001,
                outside: Point3 {
                    loc_x: -18416.0,
                    loc_y: 113310.0,
                    loc_z: -2768.0,
                },
                inside: Some(Point3 {
                    loc_x: -18416.0,
                    loc_y: 112840.0,
                    loc_z: -2768.0,
                }),
                golem: false,
                bridge_entry: Some(Point3 {
                    loc_x: -18408.0,
                    loc_y: 114024.0,
                    loc_z: -2768.0,
                }),
                golem_deploy: Some(Point3 {
                    loc_x: -18408.0,
                    loc_y: 114640.0,
                    loc_z: -2776.0,
                }),
                strike: Some(Point3 {
                    loc_x: -18416.0,
                    loc_y: 113093.0,
                    loc_z: -2768.0,
                }),
                defense_point: None,
                firing_points: &[
                    Point3 {
                        loc_x: -18460.0,
                        loc_y: 113724.0,
                        loc_z: -2768.0,
                    },
                    Point3 {
                        loc_x: -18275.0,
                        loc_y: 113681.0,
                        loc_z: -2768.0,
                    },
                ],
                counterfire: &[
                    Point3 {
                        loc_x: -18408.0,
                        loc_y: 114024.0,
                        loc_z: -2768.0,
                    },
                    Point3 {
                        loc_x: -18460.0,
                        loc_y: 113724.0,
                        loc_z: -2768.0,
                    },
                    Point3 {
                        loc_x: -18275.0,
                        loc_y: 113681.0,
                        loc_z: -2768.0,
                    },
                ],
                via: &[],
                bridge_bypass: &[
                    ZoneDef {
                        point: Point3 {
                            loc_x: -16200.0,
                            loc_y: 113950.0,
                            loc_z: -2784.0,
                        },
                        bounds: [-16585.0, 103800.0, -4700.0, -13200.0, 113880.0, -900.0],
                    },
                    ZoneDef {
                        point: Point3 {
                            loc_x: -20490.0,
                            loc_y: 113925.0,
                            loc_z: -2776.0,
                        },
                        bounds: [-22400.0, 103800.0, -4700.0, -19912.0, 113880.0, -900.0],
                    },
                ],
                defenses: &[DefenseZoneDef {
                    point: Point3 {
                        loc_x: -18416.0,
                        loc_y: 113425.0,
                        loc_z: -2768.0,
                    },
                    bounds: [-18500.0, 113090.0, -2820.0, -18200.0, 113185.0, -2700.0],
                    muster: Point3 {
                        loc_x: -18408.0,
                        loc_y: 114224.0,
                        loc_z: -2768.0,
                    },
                    rally: Point3 {
                        loc_x: -18408.0,
                        loc_y: 113720.0,
                        loc_z: -2768.0,
                    },
                    flanks: &[],
                }],
            },
            GateRouteDef {
                door: 19210003,
                outside: Point3 {
                    loc_x: -20210.0,
                    loc_y: 111381.0,
                    loc_z: -2792.0,
                },
                inside: Some(Point3 {
                    loc_x: -19600.0,
                    loc_y: 111381.0,
                    loc_z: -2776.0,
                }),
                golem: true,
                bridge_entry: None,
                golem_deploy: Some(Point3 {
                    loc_x: -21170.0,
                    loc_y: 111381.0,
                    loc_z: -2784.0,
                }),
                strike: None,
                defense_point: None,
                firing_points: &[],
                counterfire: &[
                    Point3 {
                        loc_x: -20600.0,
                        loc_y: 111450.0,
                        loc_z: -2776.0,
                    },
                    Point3 {
                        loc_x: -20500.0,
                        loc_y: 111130.0,
                        loc_z: -2776.0,
                    },
                ],
                via: &[Point3 {
                    loc_x: -20728.0,
                    loc_y: 114648.0,
                    loc_z: -2776.0,
                }],
                bridge_bypass: &[],
                defenses: &[],
            },
            GateRouteDef {
                door: 19210004,
                outside: Point3 {
                    loc_x: -16300.0,
                    loc_y: 111382.0,
                    loc_z: -2808.0,
                },
                inside: Some(Point3 {
                    loc_x: -16920.0,
                    loc_y: 111382.0,
                    loc_z: -2760.0,
                }),
                golem: true,
                bridge_entry: None,
                golem_deploy: Some(Point3 {
                    loc_x: -15340.0,
                    loc_y: 111382.0,
                    loc_z: -2824.0,
                }),
                strike: None,
                defense_point: None,
                firing_points: &[],
                counterfire: &[
                    Point3 {
                        loc_x: -15980.0,
                        loc_y: 111226.0,
                        loc_z: -2776.0,
                    },
                    Point3 {
                        loc_x: -16100.0,
                        loc_y: 111620.0,
                        loc_z: -2776.0,
                    },
                ],
                via: &[Point3 {
                    loc_x: -15944.0,
                    loc_y: 114648.0,
                    loc_z: -2848.0,
                }],
                bridge_bypass: &[],
                defenses: &[],
            },
        ],
        steps: &[
            SiegeStepDef {
                phase: "courtyard",
                artifact: None,
                zone: Some(ZoneDef {
                    point: Point3 {
                        loc_x: -18535.0,
                        loc_y: 112700.0,
                        loc_z: -2768.0,
                    },
                    bounds: [-19200.0, 111750.0, -2920.0, -17600.0, 113050.0, -2630.0],
                }),
                entry: Some(Point3 {
                    loc_x: -18416.0,
                    loc_y: 112840.0,
                    loc_z: -2768.0,
                }),
                tower: None,
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "outer_tower",
                artifact: None,
                zone: None,
                entry: Some(Point3 {
                    loc_x: -18416.0,
                    loc_y: 112840.0,
                    loc_z: -2768.0,
                }),
                tower: Some(TowerDef {
                    id: 1,
                    point: Point3 {
                        loc_x: -18169.0,
                        loc_y: 112775.0,
                        loc_z: -2384.0,
                    },
                }),
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner",
                artifact: None,
                zone: None,
                entry: None,
                tower: None,
                gate: Some(GateRouteDef {
                    door: 19210005,
                    outside: Point3 {
                        loc_x: -18212.0,
                        loc_y: 110650.0,
                        loc_z: -2520.0,
                    },
                    inside: Some(Point3 {
                        loc_x: -18200.0,
                        loc_y: 110285.0,
                        loc_z: -2512.0,
                    }),
                    golem: false,
                    bridge_entry: None,
                    golem_deploy: None,
                    strike: Some(Point3 {
                        loc_x: -18179.0,
                        loc_y: 110548.0,
                        loc_z: -2512.0,
                    }),
                    defense_point: None,
                    firing_points: &[],
                    counterfire: &[],
                    via: &[],
                    bridge_bypass: &[],
                    defenses: &[
                        DefenseZoneDef {
                            point: Point3 {
                                loc_x: -18110.0,
                                loc_y: 111600.0,
                                loc_z: -2656.0,
                            },
                            bounds: [-18580.0, 111400.0, -2570.0, -17640.0, 111590.0, -2460.0],
                            muster: Point3 {
                                loc_x: -18210.0,
                                loc_y: 111900.0,
                                loc_z: -2728.0,
                            },
                            rally: Point3 {
                                loc_x: -18280.0,
                                loc_y: 111780.0,
                                loc_z: -2704.0,
                            },
                            flanks: &[
                                Point3 {
                                    loc_x: -18330.0,
                                    loc_y: 111600.0,
                                    loc_z: -2664.0,
                                },
                                Point3 {
                                    loc_x: -17920.0,
                                    loc_y: 111620.0,
                                    loc_z: -2656.0,
                                },
                            ],
                        },
                        DefenseZoneDef {
                            point: Point3 {
                                loc_x: -18180.0,
                                loc_y: 110650.0,
                                loc_z: -2520.0,
                            },
                            bounds: [-18300.0, 110530.0, -2580.0, -17950.0, 110590.0, -2450.0],
                            muster: Point3 {
                                loc_x: -18230.0,
                                loc_y: 111110.0,
                                loc_z: -2568.0,
                            },
                            rally: Point3 {
                                loc_x: -18205.0,
                                loc_y: 110850.0,
                                loc_z: -2568.0,
                            },
                            flanks: &[],
                        },
                    ],
                }),
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner_yard",
                artifact: None,
                zone: Some(ZoneDef {
                    point: Point3 {
                        loc_x: -18180.0,
                        loc_y: 110200.0,
                        loc_z: -2512.0,
                    },
                    bounds: [-18400.0, 109900.0, -2580.0, -17800.0, 110518.0, -2450.0],
                }),
                entry: None,
                tower: None,
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner_tower",
                artifact: None,
                zone: None,
                entry: None,
                tower: Some(TowerDef {
                    id: 3,
                    point: Point3 {
                        loc_x: -18117.0,
                        loc_y: 108593.0,
                        loc_z: -2352.0,
                    },
                }),
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "seal_hall",
                artifact: None,
                zone: Some(ZoneDef {
                    point: Point3 {
                        loc_x: -18159.0,
                        loc_y: 108140.0,
                        loc_z: -2568.0,
                    },
                    bounds: [-18600.0, 107900.0, -2650.0, -17600.0, 108390.0, -2480.0],
                }),
                entry: None,
                tower: None,
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "seal",
                artifact: None,
                zone: None,
                entry: None,
                tower: None,
                gate: None,
                anchor: Some(Point3 {
                    loc_x: -18408.0,
                    loc_y: 108376.0,
                    loc_z: -2576.0,
                }),
                seal: Some(Point3 {
                    loc_x: -18108.0,
                    loc_y: 108068.0,
                    loc_z: -2448.0,
                }),
                entrances: &[
                    Point3 {
                        loc_x: -18408.0,
                        loc_y: 108376.0,
                        loc_z: -2576.0,
                    },
                    Point3 {
                        loc_x: -18038.0,
                        loc_y: 108478.0,
                        loc_z: -2576.0,
                    },
                ],
                teleport_approach: Some(Point3 {
                    loc_x: -18440.0,
                    loc_y: 108904.0,
                    loc_z: -2496.0,
                }),
            },
        ],
    },
    CastleProfileDef {
        id: 5,
        town: "aden_town",
        heading: 49152,
        camp: Point3 {
            loc_x: 148470.0,
            loc_y: 10904.0,
            loc_z: -712.0,
        },
        path_max_nodes: None,
        min_engineers: Some(1),
        courtyard: None,
        outer_tower: None,
        inner_tower: None,
        inner: None,
        inner_yard: None,
        seal_hall: None,
        hall: None,
        seal: None,
        seal_entrances: &[],
        teleport_approach: None,
        rear_exit: &[],
        town_waypoints: &[],
        crystal_rooms: &[],
        approaches: &[GateRouteDef {
            door: 24180001,
            outside: Point3 {
                loc_x: 147370.0,
                loc_y: 8729.0,
                loc_z: -488.0,
            },
            inside: Some(Point3 {
                loc_x: 147370.0,
                loc_y: 8244.0,
                loc_z: -464.0,
            }),
            golem: false,
            bridge_entry: None,
            golem_deploy: None,
            strike: Some(Point3 {
                loc_x: 147370.0,
                loc_y: 8512.0,
                loc_z: -464.0,
            }),
            defense_point: None,
            firing_points: &[],
            counterfire: &[],
            via: &[],
            bridge_bypass: &[],
            defenses: &[],
        }],
        steps: &[
            SiegeStepDef {
                phase: "courtyard",
                artifact: None,
                zone: Some(ZoneDef {
                    point: Point3 {
                        loc_x: 147370.0,
                        loc_y: 8040.0,
                        loc_z: -464.0,
                    },
                    bounds: [146000.0, 7360.0, -520.0, 148700.0, 8480.0, -420.0],
                }),
                entry: Some(Point3 {
                    loc_x: 147370.0,
                    loc_y: 8244.0,
                    loc_z: -464.0,
                }),
                tower: None,
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner",
                artifact: None,
                zone: None,
                entry: None,
                tower: None,
                gate: Some(GateRouteDef {
                    door: 24180003,
                    outside: Point3 {
                        loc_x: 146850.0,
                        loc_y: 7184.0,
                        loc_z: -464.0,
                    },
                    inside: None,
                    golem: true,
                    bridge_entry: None,
                    golem_deploy: None,
                    strike: None,
                    defense_point: Some(Point3 {
                        loc_x: 146690.0,
                        loc_y: 6816.0,
                        loc_z: -400.0,
                    }),
                    firing_points: &[],
                    counterfire: &[],
                    via: &[],
                    bridge_bypass: &[],
                    defenses: &[],
                }),
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner",
                artifact: None,
                zone: None,
                entry: None,
                tower: None,
                gate: Some(GateRouteDef {
                    door: 24180004,
                    outside: Point3 {
                        loc_x: 147401.0,
                        loc_y: 6455.0,
                        loc_z: -400.0,
                    },
                    inside: Some(Point3 {
                        loc_x: 147401.0,
                        loc_y: 5980.0,
                        loc_z: -400.0,
                    }),
                    golem: false,
                    bridge_entry: None,
                    golem_deploy: None,
                    strike: Some(Point3 {
                        loc_x: 147401.0,
                        loc_y: 6238.0,
                        loc_z: -400.0,
                    }),
                    defense_point: None,
                    firing_points: &[],
                    counterfire: &[],
                    via: &[],
                    bridge_bypass: &[],
                    defenses: &[],
                }),
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner_tower",
                artifact: None,
                zone: None,
                entry: None,
                tower: Some(TowerDef {
                    id: 2,
                    point: Point3 {
                        loc_x: 147456.0,
                        loc_y: 5834.0,
                        loc_z: 144.0,
                    },
                }),
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "seal_hall",
                artifact: None,
                zone: Some(ZoneDef {
                    point: Point3 {
                        loc_x: 147464.0,
                        loc_y: 1928.0,
                        loc_z: -464.0,
                    },
                    bounds: [147190.0, 1470.0, -490.0, 147745.0, 2110.0, -310.0],
                }),
                entry: None,
                tower: None,
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "seal",
                artifact: None,
                zone: None,
                entry: None,
                tower: None,
                gate: None,
                anchor: Some(Point3 {
                    loc_x: 147464.0,
                    loc_y: 1928.0,
                    loc_z: -464.0,
                }),
                seal: Some(Point3 {
                    loc_x: 147463.0,
                    loc_y: 1625.0,
                    loc_z: -336.0,
                }),
                entrances: &[],
                teleport_approach: Some(Point3 {
                    loc_x: 147528.0,
                    loc_y: 3368.0,
                    loc_z: -48.0,
                }),
            },
        ],
    },
    CastleProfileDef {
        id: 7,
        town: "goddard_town",
        heading: 49152,
        camp: Point3 {
            loc_x: 148656.0,
            loc_y: -43148.0,
            loc_z: -2304.0,
        },
        path_max_nodes: Some(100000),
        min_engineers: None,
        courtyard: None,
        outer_tower: None,
        inner_tower: None,
        inner: None,
        inner_yard: None,
        seal_hall: None,
        hall: None,
        seal: None,
        seal_entrances: &[],
        teleport_approach: None,
        rear_exit: &[],
        town_waypoints: &[
            Point3 {
                loc_x: 153800.0,
                loc_y: -60500.0,
                loc_z: -2720.0,
            },
            Point3 {
                loc_x: 157000.0,
                loc_y: -57500.0,
                loc_z: -3144.0,
            },
            Point3 {
                loc_x: 154208.0,
                loc_y: -51648.0,
                loc_z: -2984.0,
            },
            Point3 {
                loc_x: 152000.0,
                loc_y: -49240.0,
                loc_z: -2632.0,
            },
        ],
        crystal_rooms: &[
            CrystalRoomDef {
                key: 1,
                door: 24160018,
                post: Point3 {
                    loc_x: 144672.0,
                    loc_y: -48512.0,
                    loc_z: -1744.0,
                },
            },
            CrystalRoomDef {
                key: 2,
                door: 24160017,
                post: Point3 {
                    loc_x: 150240.0,
                    loc_y: -48512.0,
                    loc_z: -1744.0,
                },
            },
        ],
        approaches: &[GateRouteDef {
            door: 24160009,
            outside: Point3 {
                loc_x: 147556.0,
                loc_y: -45323.0,
                loc_z: -2080.0,
            },
            inside: Some(Point3 {
                loc_x: 147556.0,
                loc_y: -45808.0,
                loc_z: -2080.0,
            }),
            golem: false,
            bridge_entry: None,
            golem_deploy: None,
            strike: Some(Point3 {
                loc_x: 147556.0,
                loc_y: -45540.0,
                loc_z: -2080.0,
            }),
            defense_point: None,
            firing_points: &[],
            counterfire: &[],
            via: &[
                Point3 {
                    loc_x: 149640.0,
                    loc_y: -45624.0,
                    loc_z: -2528.0,
                },
                Point3 {
                    loc_x: 150136.0,
                    loc_y: -46104.0,
                    loc_z: -2528.0,
                },
                Point3 {
                    loc_x: 150120.0,
                    loc_y: -46120.0,
                    loc_z: -2512.0,
                },
                Point3 {
                    loc_x: 148120.0,
                    loc_y: -45320.0,
                    loc_z: -2144.0,
                },
            ],
            bridge_bypass: &[],
            defenses: &[],
        }],
        steps: &[
            SiegeStepDef {
                phase: "courtyard",
                artifact: None,
                zone: Some(ZoneDef {
                    point: Point3 {
                        loc_x: 147556.0,
                        loc_y: -45808.0,
                        loc_z: -2080.0,
                    },
                    bounds: [146850.0, -46100.0, -2180.0, 148000.0, -45573.0, -2010.0],
                }),
                entry: Some(Point3 {
                    loc_x: 147556.0,
                    loc_y: -45808.0,
                    loc_z: -2080.0,
                }),
                tower: None,
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner",
                artifact: None,
                zone: None,
                entry: None,
                tower: None,
                gate: Some(GateRouteDef {
                    door: 24160013,
                    outside: Point3 {
                        loc_x: 149125.0,
                        loc_y: -47666.0,
                        loc_z: -1600.0,
                    },
                    inside: None,
                    golem: false,
                    bridge_entry: None,
                    golem_deploy: None,
                    strike: Some(Point3 {
                        loc_x: 149022.0,
                        loc_y: -47773.0,
                        loc_z: -1600.0,
                    }),
                    defense_point: Some(Point3 {
                        loc_x: 148872.0,
                        loc_y: -47920.0,
                        loc_z: -1616.0,
                    }),
                    firing_points: &[],
                    counterfire: &[],
                    via: &[],
                    bridge_bypass: &[],
                    defenses: &[],
                }),
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner",
                artifact: None,
                zone: None,
                entry: None,
                tower: None,
                gate: Some(GateRouteDef {
                    door: 24160014,
                    outside: Point3 {
                        loc_x: 145656.0,
                        loc_y: -47704.0,
                        loc_z: -1624.0,
                    },
                    inside: None,
                    golem: false,
                    bridge_entry: None,
                    golem_deploy: None,
                    strike: Some(Point3 {
                        loc_x: 145906.0,
                        loc_y: -47773.0,
                        loc_z: -1600.0,
                    }),
                    defense_point: Some(Point3 {
                        loc_x: 146204.0,
                        loc_y: -47882.0,
                        loc_z: -1616.0,
                    }),
                    firing_points: &[],
                    counterfire: &[],
                    via: &[],
                    bridge_bypass: &[],
                    defenses: &[],
                }),
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "inner_tower",
                artifact: None,
                zone: None,
                entry: None,
                tower: Some(TowerDef {
                    id: 3,
                    point: Point3 {
                        loc_x: 147456.0,
                        loc_y: -49200.0,
                        loc_z: -1616.0,
                    },
                }),
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "seal_hall",
                artifact: Some(12832),
                zone: Some(ZoneDef {
                    point: Point3 {
                        loc_x: 148872.0,
                        loc_y: -50072.0,
                        loc_z: -1600.0,
                    },
                    bounds: [147980.0, -50800.0, -1660.0, 149200.0, -49900.0, -1440.0],
                }),
                entry: None,
                tower: None,
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "seal",
                artifact: Some(12832),
                zone: None,
                entry: None,
                tower: None,
                gate: None,
                anchor: Some(Point3 {
                    loc_x: 148568.0,
                    loc_y: -50424.0,
                    loc_z: -1568.0,
                }),
                seal: Some(Point3 {
                    loc_x: 148353.0,
                    loc_y: -50361.0,
                    loc_z: -1488.0,
                }),
                entrances: &[],
                teleport_approach: Some(Point3 {
                    loc_x: 147928.0,
                    loc_y: -48088.0,
                    loc_z: -2272.0,
                }),
            },
            SiegeStepDef {
                phase: "seal_hall",
                artifact: Some(12831),
                zone: Some(ZoneDef {
                    point: Point3 {
                        loc_x: 146072.0,
                        loc_y: -50344.0,
                        loc_z: -1600.0,
                    },
                    bounds: [145770.0, -50800.0, -1660.0, 146960.0, -49900.0, -1440.0],
                }),
                entry: None,
                tower: None,
                gate: None,
                anchor: None,
                seal: None,
                entrances: &[],
                teleport_approach: None,
            },
            SiegeStepDef {
                phase: "seal",
                artifact: Some(12831),
                zone: None,
                entry: None,
                tower: None,
                gate: None,
                anchor: Some(Point3 {
                    loc_x: 146392.0,
                    loc_y: -50408.0,
                    loc_z: -1560.0,
                }),
                seal: Some(Point3 {
                    loc_x: 146601.0,
                    loc_y: -50345.0,
                    loc_z: -1488.0,
                }),
                entrances: &[],
                teleport_approach: Some(Point3 {
                    loc_x: 146984.0,
                    loc_y: -48072.0,
                    loc_z: -2272.0,
                }),
            },
        ],
    },
];

pub const STANDARD_LAYOUTS: &[StandardLayoutDef] = &[
    StandardLayoutDef {
        castle_id: 2,
        rotation: 32768,
        town_waypoints: &[],
        bridge_bypass: &[],
    },
    StandardLayoutDef {
        castle_id: 3,
        rotation: 16384,
        town_waypoints: &[],
        bridge_bypass: &[
            ZoneDef {
                point: Point3 {
                    loc_x: 109576.0,
                    loc_y: 146696.0,
                    loc_z: -2912.0,
                },
                bounds: [110000.0, 146900.0, -4500.0, 112858.0, 149919.0, -2700.0],
            },
            ZoneDef {
                point: Point3 {
                    loc_x: 110600.0,
                    loc_y: 142456.0,
                    loc_z: -3008.0,
                },
                bounds: [110600.0, 140000.0, -4500.0, 112858.0, 142200.0, -2700.0],
            },
        ],
    },
    StandardLayoutDef {
        castle_id: 4,
        rotation: 16384,
        town_waypoints: &[],
        bridge_bypass: &[],
    },
    StandardLayoutDef {
        castle_id: 6,
        rotation: 32768,
        town_waypoints: &[
            Point3 {
                loc_x: 111784.0,
                loc_y: 224808.0,
                loc_z: -3544.0,
            },
            Point3 {
                loc_x: 124136.0,
                loc_y: 234088.0,
                loc_z: -4616.0,
            },
            Point3 {
                loc_x: 128008.0,
                loc_y: 231928.0,
                loc_z: -4432.0,
            },
            Point3 {
                loc_x: 126968.0,
                loc_y: 230264.0,
                loc_z: -4040.0,
            },
            Point3 {
                loc_x: 126968.0,
                loc_y: 228616.0,
                loc_z: -3920.0,
            },
            Point3 {
                loc_x: 125944.0,
                loc_y: 228616.0,
                loc_z: -3392.0,
            },
            Point3 {
                loc_x: 125416.0,
                loc_y: 228520.0,
                loc_z: -3288.0,
            },
            Point3 {
                loc_x: 124504.0,
                loc_y: 228520.0,
                loc_z: -3168.0,
            },
            Point3 {
                loc_x: 123912.0,
                loc_y: 228088.0,
                loc_z: -3152.0,
            },
            Point3 {
                loc_x: 123528.0,
                loc_y: 228088.0,
                loc_z: -3000.0,
            },
            Point3 {
                loc_x: 123704.0,
                loc_y: 231480.0,
                loc_z: -2304.0,
            },
            Point3 {
                loc_x: 123768.0,
                loc_y: 231544.0,
                loc_z: -2224.0,
            },
            Point3 {
                loc_x: 124040.0,
                loc_y: 231944.0,
                loc_z: -2008.0,
            },
            Point3 {
                loc_x: 124344.0,
                loc_y: 232680.0,
                loc_z: -1848.0,
            },
            Point3 {
                loc_x: 124344.0,
                loc_y: 238840.0,
                loc_z: -2776.0,
            },
            Point3 {
                loc_x: 119800.0,
                loc_y: 238840.0,
                loc_z: -2432.0,
            },
            Point3 {
                loc_x: 118648.0,
                loc_y: 239112.0,
                loc_z: -1976.0,
            },
        ],
        bridge_bypass: &[],
    },
];
