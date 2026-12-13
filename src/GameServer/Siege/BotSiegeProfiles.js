'use strict';

const { GLUDIO, CASTLES } = require('./Rules');
const point = (locX, locY, locZ) => ({ locX, locY, locZ });

// Gludio. The seal point is the grounded landing on the altar steps.
const outerTower = { id: 1, point: point(-18169, 112775, -2384) };
const innerTower = { id: 3, point: point(-18117, 108593, -2352) };
// All three breaches converge in the same courtyard and take the same route to the hall.
const towersOnPath = [outerTower, innerTower];
const approaches = [
    { door: 19210001, bridgeEntry: point(-18408, 114024, -2768),
        golemDeploy: point(-18408, 114640, -2776),
        bridgeBypass: [
            { bounds: [-16585, 103800, -4700, -13200, 113880, -900], point: point(-16200, 113950, -2784) },
            { bounds: [-22400, 103800, -4700, -19912, 113880, -900], point: point(-20490, 113925, -2776) },
        ],
        defenses: [{ bounds: [-18500, 113090, -2820, -18200, 113185, -2700], point: point(-18416, 113425, -2768),
            muster: point(-18408, 114224, -2768), rally: point(-18408, 113720, -2768) }],
        outside: point(-18416, 113310, -2768), strike: point(-18416, 113093, -2768),
        firingPoints: [point(-18460, 113724, -2768), point(-18275, 113681, -2768)],
        counterfire: [point(-18408, 114024, -2768), point(-18460, 113724, -2768), point(-18275, 113681, -2768)],
        inside: point(-18416, 112840, -2768) },
    // Turn outside the corner. A direct diagonal from camp can enter the
    // protected castle grounds before the attackers reach the side wall.
    { door: 19210003, via: [point(-20728, 114648, -2776)], outside: point(-20210, 111381, -2792), inside: point(-19600, 111381, -2776), golem: true,
        golemDeploy: point(-21170, 111381, -2784), counterfire: [point(-20600, 111450, -2776), point(-20500, 111130, -2776)] },
    { door: 19210004, via: [point(-15944, 114648, -2848)], outside: point(-16300, 111382, -2808), inside: point(-16920, 111382, -2760), golem: true,
        golemDeploy: point(-15340, 111382, -2824), counterfire: [point(-15980, 111226, -2776), point(-16100, 111620, -2776)] }
].map(approach => ({ ...approach, towers: towersOnPath }));
const gludio = {
    id: GLUDIO.id, town: GLUDIO.town, heading: 49152, approaches, camp: point(-16240, 116360, -3144),
    courtyard: { point: point(-18535, 112700, -2768), bounds: [-19200, 111750, -2920, -17600, 113050, -2630] },
    outerTower,
    rearExit: [point(-18040, 107064, -2648), point(-17976, 106920, -2888)],
    inner: { door: 19210005, outside: point(-18212, 110650, -2520), strike: point(-18179, 110548, -2512),
        inside: point(-18200, 110285, -2512),
        defenses: [
            { bounds: [-18580, 111400, -2570, -17640, 111590, -2460], point: point(-18110, 111600, -2656),
                flanks: [point(-18330, 111600, -2664), point(-17920, 111620, -2656)],
                muster: point(-18210, 111900, -2728), rally: point(-18280, 111780, -2704) },
            { bounds: [-18300, 110530, -2580, -17950, 110590, -2450], point: point(-18180, 110650, -2520),
                muster: point(-18230, 111110, -2568), rally: point(-18205, 110850, -2568) }
        ] },
    innerYard: { point: point(-18180, 110200, -2512), bounds: [-18400, 109900, -2580, -17800, 110518, -2450] },
    innerTower,
    sealHall: { point: point(-18159, 108140, -2568), bounds: [-18600, 107900, -2650, -17600, 108390, -2480] },
    hall: point(-18408, 108376, -2576), seal: point(-18108, 108068, -2448),
    sealEntrances: [point(-18408, 108376, -2576), point(-18038, 108478, -2576)],
    teleportApproach: point(-18440, 108904, -2496)
};

function standardSteps(profile) {
    const { courtyard, outerTower, inner, innerYard, innerTower, sealHall, hall, seal, approaches } = profile;
    return [
        { phase: 'courtyard', zone: courtyard, entry: approaches[0].inside },
        { phase: 'outer_tower', tower: outerTower, entry: approaches[0].inside },
        { phase: 'inner', gate: inner },
        { phase: 'inner_yard', zone: innerYard, passage: inner },
        { phase: 'inner_tower', tower: innerTower, passage: inner },
        { phase: 'seal_hall', zone: sealHall, passage: inner },
        { phase: 'seal', anchor: hall, seal, entrances: profile.sealEntrances, passage: inner, teleportApproach: profile.teleportApproach }
    ];
}

gludio.steps = standardSteps(gludio);

const adenGate = { door: 24180001, outside: point(147370, 8729, -488),
    strike: point(147370, 8512, -464), inside: point(147370, 8244, -464) };
const adenWall = { door: 24180003, outside: point(146850, 7184, -464), defensePoint: point(146690, 6816, -400), golem: true };
const adenInner = { door: 24180004, outside: point(147401, 6455, -400), strike: point(147401, 6238, -400),
    inside: point(147401, 5980, -400) };
const adenTower = { id: 2, point: point(147456, 5834, 144) };
const aden = {
    id: 5, town: 'aden_town', heading: 49152, camp: point(148470, 10904, -712), minEngineers: 1,
    approaches: [{ ...adenGate, towers: [adenTower] }],
    steps: [
        { phase: 'courtyard', entry: adenGate.inside, zone: { point: point(147370, 8040, -464),
            bounds: [146000, 7360, -520, 148700, 8480, -420] } },
        { phase: 'inner', gate: adenWall },
        { phase: 'inner', gate: adenInner },
        { phase: 'inner_tower', tower: adenTower },
        { phase: 'seal_hall', zone: { point: point(147464, 1928, -464),
            bounds: [147190, 1470, -490, 147745, 2110, -310] } },
        { phase: 'seal', anchor: point(147464, 1928, -464), seal: point(147463, 1625, -336), teleportApproach: point(147528, 3368, -48) }
    ]
};

const goddardGate = {
    door: 24160009, outside: point(147556, -45323, -2080), strike: point(147556, -45540, -2080),
    inside: point(147556, -45808, -2080),
    // The east approach climbs from the lower exterior road to the raised gate terrace.
    via: [point(149640, -45624, -2528), point(150136, -46104, -2528),
        point(150120, -46120, -2512), point(148120, -45320, -2144)]
};
const goddardEast = { door: 24160013, outside: point(149125, -47666, -1600), strike: point(149022, -47773, -1600),
    defensePoint: point(148872, -47920, -1616) };
const goddardWest = { door: 24160014, outside: point(145656, -47704, -1624), strike: point(145906, -47773, -1600),
    defensePoint: point(146204, -47882, -1616) };
const goddardTower = { id: 3, point: point(147456, -49200, -1616) };
const goddard = {
    id: 7, town: 'goddard_town', heading: 49152, camp: point(148656, -43148, -2304), pathMaxNodes: 100000,
    // Guard the entrance to each side crystal chamber from the courtyard side
    // of its service door. The tower itself stands inside the sealed chamber.
    crystalRooms: {
        1: { door: 24160018, post: point(144672, -48512, -1744) },
        2: { door: 24160017, post: point(150240, -48512, -1744) }
    },
    townWaypoints: [point(153800, -60500, -2720), point(157000, -57500, -3144),
        point(154208, -51648, -2984), point(152000, -49240, -2632)],
    approaches: [{ ...goddardGate, towers: [goddardTower] }],
    steps: [
        { phase: 'courtyard', entry: goddardGate.inside, zone: { point: goddardGate.inside,
            bounds: [146850, -46100, -2180, 148000, -45573, -2010] } },
        { phase: 'inner', gate: goddardEast },
        { phase: 'inner', gate: goddardWest },
        { phase: 'inner_tower', tower: goddardTower },
        { phase: 'seal_hall', artifact: 12832, zone: { point: point(148872, -50072, -1600),
            bounds: [147980, -50800, -1660, 149200, -49900, -1440] } },
        { phase: 'seal', artifact: 12832, anchor: point(148568, -50424, -1568), seal: point(148353, -50361, -1488), teleportApproach: point(147928, -48088, -2272) },
        { phase: 'seal_hall', artifact: 12831, zone: { point: point(146072, -50344, -1600),
            bounds: [145770, -50800, -1660, 146960, -49900, -1440] } },
        { phase: 'seal', artifact: 12831, anchor: point(146392, -50408, -1560), seal: point(146601, -50345, -1488), teleportApproach: point(146984, -48072, -2272) }
    ]
};

// These four castles use the same floor plan. Anchor it on the first outer
// leaf and resolve each waypoint on the corresponding floor in native geodata.
const standardLayouts = new Map([
    [2, { rotation: 32768 }],
    // Giran's side camps need to round the bank before heading for the bridge.
    [3, { rotation: 16384, bridgeBypass: [
        { bounds: [110000, 146900, -4500, 112858, 149919, -2700], point: point(109576, 146696, -2912) },
        { bounds: [110600, 140000, -4500, 112858, 142200, -2700], point: point(110600, 142456, -3008) }
    ] }],
    [4, { rotation: 16384 }],
    [6, { rotation: 32768, townWaypoints: [
        point(111784, 224808, -3544), point(124136, 234088, -4616), point(128008, 231928, -4432),
        point(126968, 230264, -4040), point(126968, 228616, -3920), point(125944, 228616, -3392),
        point(125416, 228520, -3288), point(124504, 228520, -3168), point(123912, 228088, -3152),
        point(123528, 228088, -3000), point(123704, 231480, -2304), point(123768, 231544, -2224),
        point(124040, 231944, -2008), point(124344, 232680, -1848), point(124344, 238840, -2776),
        point(119800, 238840, -2432), point(118648, 239112, -1976)
    ] }]
]);
const profiles = new Map([gludio, aden, goddard].map(profile => [profile.id, profile]));

function standardProfile(castle, { rotation, townWaypoints, bridgeBypass }) {
    const geo = invoke('GameServer/Geodata/GeodataEngine');
    const origin = GLUDIO.doors[0].position;
    const front = castle.doors.find(door => door.group === 'outer');
    const interior = castle.doors.find(door => door.group === 'inner');
    const walls = castle.doors.filter(door => door.group === 'wall');
    const target = front.position;
    function transform({ locX, locY, locZ }) {
        const dx = locX - origin.locX;
        const dy = locY - origin.locY;
        return point(target.locX + (rotation === 32768 ? -dx : -dy),
            target.locY + (rotation === 32768 ? -dy : dx), target.locZ + locZ - origin.locZ);
    }
    function ground(from) {
        const to = transform(from);
        return { ...to, locZ: geo.getHeight(to.locX, to.locY, to.locZ) };
    }
    function zone(from) {
        const [x1, y1, z1, x2, y2, z2] = from.bounds;
        const a = transform(point(x1, y1, z1));
        const b = transform(point(x2, y2, z2));
        return {
            point: ground(from.point),
            bounds: [Math.min(a.locX, b.locX), Math.min(a.locY, b.locY), a.locZ,
                Math.max(a.locX, b.locX), Math.max(a.locY, b.locY), b.locZ]
        };
    }
    function doorRoute(from, door) {
        const result = { door, outside: ground(from.outside), inside: ground(from.inside) };
        if (from.golem) result.golem = true;
        for (const key of ['bridgeEntry', 'golemDeploy', 'strike']) {
            if (from[key]) result[key] = ground(from[key]);
        }
        if (from.firingPoints) result.firingPoints = from.firingPoints.map(ground);
        if (from.counterfire) result.counterfire = from.counterfire.map(ground);
        if (from.via) result.via = from.via.map(ground);
        if (from.defenses) result.defenses = from.defenses.map(defense => ({
            ...zone(defense), muster: ground(defense.muster), rally: ground(defense.rally),
            flanks: defense.flanks?.map(ground)
        }));
        return result;
    }
    const outerTower = { id: gludio.outerTower.id, point: ground(gludio.outerTower.point) };
    const innerTower = { id: gludio.innerTower.id, point: ground(gludio.innerTower.point) };
    const profile = {
        id: castle.id, town: castle.town, townWaypoints, heading: (gludio.heading + rotation) % 65536,
        camp: ground(gludio.camp), courtyard: zone(gludio.courtyard), outerTower, innerTower,
        rearExit: gludio.rearExit.map(ground),
        approaches: [front, ...walls].map((door, index) => ({
            ...doorRoute(gludio.approaches[index], door.id), towers: [outerTower, innerTower]
        })),
        inner: doorRoute(gludio.inner, interior.id), innerYard: zone(gludio.innerYard),
        sealHall: zone(gludio.sealHall), hall: ground(gludio.hall), seal: ground(gludio.seal),
        sealEntrances: gludio.sealEntrances.map(ground), teleportApproach: ground(gludio.teleportApproach)
    };
    if (bridgeBypass) profile.approaches[0].bridgeBypass = bridgeBypass;
    profile.steps = standardSteps(profile);
    return profile;
}

function profileFor(id) {
    if (!profiles.has(id) && standardLayouts.has(id)) {
        profiles.set(id, standardProfile(CASTLES.find(castle => castle.id === id), standardLayouts.get(id)));
    }
    return profiles.get(id);
}

function advanceBetween(from, to, heading) {
    const angle = heading * Math.PI / 32768;
    return (to.locX - from.locX) * Math.cos(angle) + (to.locY - from.locY) * Math.sin(angle);
}

function onFieldSide(route, point, origin = route.outside) {
    return (point.locX - origin.locX) * (route.outside.locX - route.inside.locX)
        + (point.locY - origin.locY) * (route.outside.locY - route.inside.locY) >= 0;
}

module.exports = { profileFor, advanceBetween, onFieldSide };
