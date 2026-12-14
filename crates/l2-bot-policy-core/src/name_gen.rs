//! Pure-safe Rust implementation of the 2000-2015 Lineage 2 era community bot name generator.
//!
//! Static pools live in `.rodata` (`&[&str]`) to avoid V8 heap bloat while preserving exact
//! JS hashing, category resolution, leet-speak, vintage casing, framing, and 4-16 ASCII bounds.

const VENDOR_POOL: &[&str] = &[
    "Mats4Sale", "ShopBot", "LowPrice", "Banker", "AdenaGod", "CheapMats",
    "AdenaPls", "SellMats", "BuyMats", "BestPrice", "ForgeMaster", "SpoilSell",
    "AdenaFarmer", "DwarfShop", "TopCraft", "CheapCraft", "Store", "MarketKing",
    "Bargain", "QuickSell", "Wholesale", "FreeCraft", "AdenaStore", "BulkBuyer",
    "DiscountMats", "CraftService", "AnvilShop", "MatsDealer", "EmpireTrade",
    "CashFlow", "GiranBank", "GiranExpress", "OreDealer", "LeatherShop",
    "EnchantShop", "ShotDepot", "SoulShop", "SpiritDepot", "RecipeDealer",
    "KeyMats", "PartSeller", "DwarfWarehouse", "AdenaFactory", "ResourceKing",
    "PawnShop", "GiranBroker", "TradePost", "CornerShop", "CraftMart", "ItemBazaar",
    "VendorBoy", "CheapDyes", "GemStore", "ScrollDepot", "AdenaSupply", "ForgeHouse",
    "MatsTrader", "AdenaKing", "CraftKing", "DwarfTrader", "GiranTrader", "CheapShots",
    "SoulshotShop", "SpiritshotShop", "CrystalDealer", "OreShop", "IronDealer", "CoalDealer",
    "StemDealer", "VarnishShop", "SuedeDealer", "ThreadShop", "StoneDealer", "BoneDealer",
    "CharcoalShop", "AnimalSkin", "BraidedHemp", "SteelMaker", "MithrilDealer", "AdamantiteShop",
    "SilverDealer", "GemDealer", "CrystalShop", "MaterialGuy", "MatsMarket", "MatsDepot",
    "MatsWarehouse", "MatsFactory", "MatsKing", "MatsEmpire", "MatsExpress", "MatsHouse",
    "CraftDealer", "CraftTrader", "CraftFactory", "CraftDepot", "CraftKingdom", "CraftDwarf",
    "DwarfCraft", "DwarfForge", "DwarfMarket", "DwarfDealer", "DwarfMats", "DwarfBank",
    "DwarfMerchant", "DwarfMart", "DwarfTrade", "DwarfFactory", "DwarfMaster", "DwarfSmith",
    "GiranShop", "GiranMarket", "GiranMart", "GiranMerchant", "GiranDealer", "GiranCraft",
    "GiranMats", "GiranForge", "GiranStore", "GiranTrade", "GiranVendor", "GiranDepot",
    "AdenaDealer", "AdenaTrader", "AdenaMarket", "AdenaMart", "AdenaMerchant", "AdenaBanker",
    "AdenaDepot", "AdenaWarehouse", "AdenaExpress", "AdenaTraderX", "AdenaMaker", "AdenaLord",
    "RichDwarf", "PoorDwarf", "TradeMaster", "TradeKing", "TradeLord", "TradeDealer",
    "TradeVendor", "TradeHouse", "TradeDepot", "TradeMarket", "TradeMart", "TradeCenter",
    "BestMats", "GoodMats", "FastMats", "FreshMats", "RareMats", "PrimeMats",
    "TopMats", "ProMats", "MegaMats", "SuperMats", "UltraMats", "RealMats",
    "CheapOre", "CheapSteel", "CheapSoulshots", "CheapScrolls", "CheapCrystals", "CheapRecipes",
    "CheapParts", "CheapGems", "CheapLeather", "CheapSuede", "CheapVarnish", "CheapStem",
    "BuyEverything", "SellEverything", "BuyAllMats", "SellAllMats", "NeedMats", "NeedAdena",
    "NeedCrystals", "NeedOre", "NeedRecipes", "NeedParts", "NeedShots", "NeedScrolls",
    "RecipeShop", "RecipeMarket", "RecipeMart", "RecipeMaster", "RecipeKing", "RecipeTrader",
    "RecipeStore", "RecipeHouse", "RecipeDepot", "RecipeVendor", "RecipeBroker", "RecipeDwarf",
    "SoulshotDealer", "SoulshotDepot", "SoulshotMart", "SoulshotKing", "SoulshotTrader", "SoulshotGuy",
    "SpiritshotDealer", "SpiritshotMart", "SpiritshotKing", "SpiritshotTrader", "SpiritshotGuy", "SpiritshotDepot",
    "ScrollDealer", "ScrollShop", "ScrollMarket", "ScrollMart", "ScrollTrader", "ScrollKing",
    "EnchantDealer", "EnchantMarket", "EnchantMart", "EnchantTrader", "EnchantKing", "EnchantMaster",
    "CrystalKing", "CrystalTrader", "CrystalMarket", "CrystalMart", "CrystalDepot", "CrystalMaster",
    "GemKing", "GemTrader", "GemMarket", "GemMart", "GemDealerX", "GemMaster",
    "ForgeKing", "ForgeLord", "ForgeDealer", "ForgeTrader", "ForgeMarket", "ForgeDepot",
    "SmithMaster", "SmithShop", "SmithDealer", "SmithTrader", "SmithForge", "SmithMarket",
    "SpoilTrader", "SpoilMarket", "SpoilDealer", "SpoilKing", "SpoilMats", "SpoilShop",
    "MarketMaster", "MarketLord", "MarketDealer", "MarketTrader", "MarketDwarf", "MarketBoss",
    "MerchantKing", "MerchantLord", "MerchantDwarf", "MerchantGuy", "MerchantPro", "MerchantX",
];

const DWARF_POOL: &[&str] = &[
    "SpoilMe", "Sweeper", "MiniTank", "FatBoy", "Shorty", "Stout", "Anvil",
    "SpoilKing", "Swept", "GoldDigger", "Pickaxe", "LilHammer", "MiniMe",
    "HeavyLoad", "Crusher", "OreMiner", "SmallBeast", "StoneBreaker", "BeardPower",
    "PocketTank", "Chubby", "Greedy", "Nugget", "MineCart", "IronBeard", "Rubble",
    "DeepDelver", "Gimlet", "Clansmith", "Stumpy", "DwarvenRage", "SmashHead",
    "Piledriver", "Bedrock", "GoldRush", "Payday", "Quarry", "Boulderdash",
    "Spanned", "MithrilGrip", "ForgeSpike", "KegBeard", "RockChewer", "HeavyGut",
    "PocketSize", "ShortFuse", "Granite", "Basalt", "CoalFace", "IronGut",
    "Sledge", "Bulldozer", "MiniBeast", "ToughDwarf", "Sparks", "DeepMiner",
    "Cucel", "Madenci", "KocaSakal", "Demirci", "Altinci", "Kazmaci",
    "Tontis", "TasKafa", "KisaBacak", "Cevherci", "Gobekli", "UstaCekic",
    "Zwergi", "Eisenbart", "Kleiner", "Bergmann", "Schmiedl", "Erzjager",
    "Goldbart", "Steinkopf", "Hammerchen", "KohleMann", "Dickbauch",
    "Kupferbart", "AnaoBrabo", "Baixinho", "Barbudo", "Mineirinho",
    "Ferreiro", "Pedreira", "OuroLouco", "Martelinho", "Gordinho",
    "CavaTudo", "PedraDura", "Rachador", "KontoPodaros", "Sideras",
    "Nanos", "Skliros", "Petrokefali", "Moustakas", "Tsakmakis",
    "Karbounas", "Skaptis", "Vrachos", "Mikroulis", "Chontros",
    "Borodach", "Kuznets", "Rudokop", "Tolstyi", "Korotysh",
    "Kamnegryz", "Zolotnik", "Shahter", "Molotok",
];

const DAGGER_POOL: &[&str] = &[
    "BehindYou", "Backstab", "CritHax", "Sneaky", "LethalBlow", "Deadly",
    "Shank", "Trickster", "BlindSpot", "GhostWalk", "Stabber", "Bleed",
    "Stealth", "QuickStab", "Shade", "FastKnife", "ShadowStep", "BackStabber",
    "SilentStab", "ThroatCut", "Heartseeker", "DaggerPro", "Shiv", "ShadowBlade",
    "Ambush", "GutStab", "Surprise", "VenomBlade", "GhostDagger", "Switchblade",
    "Pinch", "Blink", "ShadowDash", "FatalStrike", "Nightfall", "Stiletto",
    "KidneyShot", "Cloak", "Vanish", "Assassinate", "PoisonEdge", "ShankYou",
    "ColdSteel", "RazorEdge", "SilentKill", "ShadowStab", "FadeOut", "Blindside",
    "Cutthroat", "Slice", "Dice", "Ghostly", "Razor", "Viper", "Venom", "Toxin",
    "Scar", "Dexter", "Sylar", "Riddick", "Specter", "Phantom", "Wraith",
    "Arkadan", "Bicakci", "SessizOlum", "Golge", "Keskin", "Pusu",
    "HainBicak", "Karanlik", "Sirtindan", "KanliBicak", "GizliVurus",
    "TekBicak", "Katil", "Zehirli", "GeceAvci",
    "Meuchler", "Dolch", "Hinterhalt", "SchattenTod", "Messerheld",
    "LeiseKlinge", "NachtStich", "BlutDolch", "GiftKlinge", "Ruckstich",
    "Assassino", "Facada", "Sorrateiro", "Punhal", "NaSombra",
    "CortaGarganta", "Emboscada", "Veneno", "MataQuieto", "Costas",
    "Laminal", "FacaCega", "Sangrento",
    "Mahairas", "Skia", "Dolofonos", "PisoPlati", "Kryfos",
    "Nychtovatis", "Fidi", "Dilitirio", "MavriLepi", "Kopis",
    "Tihiy", "Kinzhal", "Ubiytsa", "Ten", "Nochnik",
    "Krovnik", "Yadovityi", "Zasada", "Rezhik", "ZaSpinoy",
    "Nevidimka", "Klinok", "Temniy", "Reznya",
];

const ARCHER_POOL: &[&str] = &[
    "Sniper", "DoubleShot", "OneArrow", "KiteGod", "LongShot", "ArrowRain",
    "EagleEye", "DeadEye", "OutOfRange", "BowMaster", "Bullseye", "Snipe",
    "FastBow", "Hawkeye", "ArrowBoy", "Kiter", "OneShot", "FarShot",
    "Piercing", "Headshot", "StunShot", "WindRunner", "Bowstring", "Sharpshooter",
    "RangeGod", "SkyHunter", "ArrowDrop", "FarReach", "QuickShot", "Fletching",
    "Crossbow", "Quiver", "Distance", "LongRange", "Pinpoint", "Overwatch",
    "ApexShot", "GhostArrow", "TrueAim", "Marksman", "TargetAcquired", "FlightTime",
    "Rainmaker", "ArrowFall", "DeadlyAim", "ClearShot", "BowPro", "Recurve",
    "ArrowStorm", "FastArrow", "Windshot", "TrueShot", "Maverick", "Cobra",
    "Okcu", "TekOk", "KartalGoz", "Uzakci", "Yayci", "TamIsabet",
    "KaraOk", "RuzgarOku", "AvciOk", "DeliciOk", "UzakVurus",
    "Bogner", "Pfeilhagel", "Adlerauge", "Fernschuss", "Treffer",
    "Waldjager", "ScharfPfeil", "BogenHeld", "Weitschuss", "WindPfeil",
    "Arqueiro", "FlechaCerta", "OlhoDeAguia", "TiroLonge", "Flechada",
    "Cacador", "MiraBoa", "ChuvaFlecha", "ArcoForte", "TiroSeco",
    "Toxotis", "Velos", "Aetomati", "Makrinos", "Kynigos",
    "AnemosVelos", "StoKentro", "Toxaras", "GrigoroVelos", "MatiAetou",
    "Luchnik", "Strela", "Metkiy", "Dalniy", "Sokol",
    "Ohhotnik", "VeterStrel", "Tochniy", "LukMaster", "BystrayaStrela",
    "BezPromaha", "OrlinyiGlaz", "Dalnoboy",
];

const MAGE_POOL: &[&str] = &[
    "HydroBlast", "Prominence", "DarkVortex", "CorpseBurst", "GlassCannon",
    "Overhit", "Nuke", "Zap", "Boom", "SpellBlast", "SlowCast", "Fireball",
    "FrostBolt", "BoneSpear", "DeathSpike", "WildMagic", "Nuker", "ManaBurn",
    "Ignis", "ArcanePower", "Spellbinder", "Surrender", "CurseGloomy", "Blizzard",
    "SolarFlare", "Erase", "CurseDeath", "ChaosMage", "DarkCast", "SoulVortex",
    "VampiricClaw", "InfernoMage", "IceStorm", "SleepPls", "Silence", "CorpseLife",
    "BSpark", "FrostGod", "Pyro", "AquaBlast", "Flare", "SpellCrusher",
    "ArcaneLord", "DarkBuster", "FlameStrike", "Freeze", "DeepFreeze", "ShadowFlare",
    "Doom", "Inferno", "Abyss", "Void", "Ruin", "Decay", "Blight", "Ashen", "Rift",
    "Buyucu", "KaraBuyu", "Atesci", "Buzcu", "RuhEmici", "Lanetci",
    "Alev", "KaraRuh", "Yildirimci", "Donmus", "OlumBuyusu",
    "Hexer", "FeuerMagier", "EisHexe", "DunkelZauber", "SeelenRaub",
    "FlammenKind", "FrostHexer", "TodesMagie", "BlitzMage", "NachtHexe",
    "MagoLoko", "Feiticeiro", "FogoBrabo", "GeloPuro", "AlmaNegra",
    "Bruxao", "ChamaViva", "MorteMagica", "Trovao", "Congelado",
    "Magos", "Fotia", "Pagomenos", "MavriMageia", "Psihofagos",
    "Kataramenos", "Astrapi", "Flogas", "Skotinos", "Nekromantis",
    "Koldun", "Moroz", "Ognennyi", "CherniyMag", "Dushegrab",
    "Proklyatyi", "Molniya", "Ledyanoy", "TemnyiMag", "Nekromant",
    "Ogon", "Mraz", "Zaklinatel", "SmertMag", "NochKoldun",
    "Pogibely",
];

const TANK_POOL: &[&str] = &[
    "MeatShield", "HateMe", "StunLock", "IronWall", "CantDie", "AggroPls",
    "Bunker", "ShieldStun", "Fortress", "Vengeance", "Stunner", "TinCan",
    "HoldAggro", "Bodyguard", "MainTank", "Aegis", "NoDamage", "DefendMe",
    "ShieldBash", "UltimateDef", "TouchOfLife", "DarkPanther", "Tribunal", "Judgment",
    "PaliGod", "Avenger", "HolyArmor", "ShieldWall", "Unstoppable", "Bastion",
    "BrickWall", "IronHide", "Reflect", "HeavyPlate", "ShieldBlock", "Provoke",
    "TauntMe", "Gargoyle", "Bulwark", "Sentinel", "PaladinPro", "DarkKnight",
    "SteelWall", "Absorb", "Ironclad", "TitanWall", "Vanguard", "Arbiter",
    "Tremor", "Sunder",
    "Kalkan", "TasDuvar", "Olmez", "Dayanikli", "KocaZirh",
    "DemirKale", "OnSaf", "Sarsilmaz", "Zirhli", "KalkanUsta",
    "SchildMann", "Eisenwand", "Unsterblich", "PanzerBert", "Festung",
    "StahlHaut", "Blocker", "Mauer", "RitterTank", "DickPlatte",
    "TanqueBrabo", "Muralha", "Escudao", "NaoMorro", "FerroPuro",
    "SeguraTudo", "PedraViva", "Blindado", "Parede", "Cavaleiro",
    "Aspida", "Teihos", "Atromitos", "Siderenios", "Frourios",
    "VrachosTank", "Athanatos", "Fylakas", "Palikari", "Thoras",
    "Shit", "Stena", "Bronya", "Krepost", "Zheleznyi",
    "Neubivaem", "Zashitnik", "Tverdiy", "Latnik", "Bogatyr",
];

const BUFFER_POOL: &[&str] = &[
    "BuffSlave", "NeedMana", "HealBot", "FreeBuff", "ManaBattery", "Medkit",
    "ResPls", "CleanseMe", "NoblessePls", "HolyLight", "FullBuff", "BuffBot",
    "HealOrDie", "Recharge", "Lifeline", "Blessing", "ManaPls", "MajorHeal",
    "GreaterHeal", "ChainHealer", "PartyHeal", "Trance", "DryadRoot", "WindWalkBot",
    "HasteBot", "BatteryPack", "EmergencyRes", "Salvation", "Purify", "LifeFeast",
    "SealOfSilence", "SoulCry", "ChantLord", "GodSupport", "PocketHeal", "Nurse",
    "FirstAid", "ManaFeeder", "HealMachine", "SafeGuard", "Seraphic", "DivineHeal",
    "AuraHeal", "ManaRestore", "Sanctuary", "Vitalizer", "SupportGod", "ProphetBoy",
    "Sifaci", "CanBas", "ManaVer", "Diriltici", "Kutsayan", "Destekci",
    "CanDoldur", "DuaEt", "HizVer",
    "Heiler", "Segner", "ManaSpender", "LebensRetter", "BuffMich",
    "Priester", "HeilDich", "SegenMann", "ManaQuelle",
    "Curandeiro", "BenzeTudo", "ManaAi", "Ressuscita", "Padrezinho",
    "CuraNoob", "VidaCheia", "Benzao", "DaBuff",
    "Giatraki", "Evlogia", "ManaDose", "Anastasi", "Therapeia",
    "PapasBuff", "ZoiMou", "Voitheia", "Agios",
    "Lekar", "Baffer", "ManaDavai", "Voskresi", "Celitel",
    "Blagoslov", "Zhizn", "Podderzhka", "Svyatoy", "HilniMenya",
    "ManaBrat", "Spasatel", "Vrach",
];

const MELEE_POOL: &[&str] = &[
    "FrenzyBoy", "RedHP", "SonicBlaster", "TripleSlash", "Whirlwind",
    "PoleFarm", "Crush", "DualWield", "RageMode", "Zealot", "Bison",
    "FistOfFury", "GladGod", "DestroKing", "HulkSmash", "OverPower",
    "Berserk", "LionHeart", "FatalStrike", "HammerCrush", "ThunderStorm", "Earthquake",
    "SonicBuster", "Hurricane", "TotemWolf", "TotemOgre", "GutsBoy", "FrenzyGod",
    "Buster", "SoulBreaker", "IronPunch", "HeavyBlade", "SpinToWin", "PoleKing",
    "BattleRoar", "RageQuit", "TitanGod", "DualMaster", "FuryStrike", "FistMaster",
    "Feral", "Savage", "Brutal", "Rancor", "Stryker", "Guts",
    "Yumrukcu", "Baltaci", "Savasci", "KafaKiran", "Delikanli",
    "VurKac", "KilicUsta", "DeliOglan", "Ezici",
    "Schlager", "AxtMann", "Prugler", "KlingenHans", "WutKerl",
    "Haudrauf", "KampfSau", "Brecher", "FaustHeld",
    "Porreiro", "Machadao", "QuebraTudo", "Brigador", "Porrada",
    "Esmaga", "MaoPesada", "Furioso", "CortaTudo",
    "Maxitis", "Tsekouri", "Spastis", "Varis", "Trelos",
    "Gkremistis", "Gronthia", "Sfagi", "Polemisti",
    "Rubaka", "Topor", "Drakun", "BerserkRus", "Kulak",
    "Lomatel", "Buynyi", "Sechka", "Mordoboy", "Tyazhelyi",
];

const DANCER_POOL: &[&str] = &[
    "DanceSlave", "SongSlave", "FuryDance", "EarthSong", "FireDance",
    "HunterSong", "WaterSong", "PartyBuff", "SwSBot", "BDBot", "DualDancer",
    "VampDance", "WarriorDance", "Inspiration", "WindSong", "Meditation",
    "VitalitySong", "MysticDance", "ShadowDance", "BladeSinger", "SwordDancer",
    "BuffBotBD", "BuffBotSwS", "DuoBuffer", "SingForYou", "DanceForYou",
    "Tempo", "Rhythm", "SongMaster", "DanceMaster", "TwoSwords", "BladeWaltz",
    "SirensDance", "SongOfLife", "DualSinger", "SirenSong", "DanceFlow",
    "Dansci", "Sarkici", "KilicDans", "GeceDans", "Sazci", "Oynak",
    "Ritimci",
    "Tanzer", "Sanger", "KlingenTanz", "NachtLied", "TanzBert",
    "LiedMann", "Rhythmus",
    "Dancarino", "Cantador", "DancaAi", "CantaMais", "RitmoLoko",
    "DuasLaminas", "Serenata",
    "Horeftis", "Tragoudi", "Xoros", "DyoSpathia", "Rythmos",
    "NyhtaXoros", "Melodia",
    "Tantsor", "Pevets", "Pesnya", "DvaMecha", "Ritm",
    "Plyashi", "NochnoyTants", "Bayan",
];

const PVP_POOL: &[&str] = &[
    "SitDown", "DropAdena", "Pwnage", "Ownage", "DontCry", "NoMercy", "DiePls",
    "Back2Town", "CleanKill", "Vendetta", "GetRekt", "Owned", "Lag", "Disconnect",
    "Ransom", "Ruthless", "OneHit", "DeathKiller", "Reaper", "Nemesis", "Pain",
    "Headshot", "Lethal", "Outplay", "RageQuit", "SilentKill", "Overkill",
    "TargetFound", "GgNoob", "NoobSlayer", "CryMore", "EzPz", "GgEasy", "FeedMe",
    "TrashTalk", "PkCounter", "RedKarma", "TownScroll", "FloorLover", "GraveDigger",
    "Punisher", "Executioner", "Carnage", "FatalError", "Dominance", "Bloodlust",
    "Ares", "Vandal", "Rapture", "Revolt", "Riot", "Havoc", "Chaos", "Panic",
    "Rage", "Wrath", "Grudge", "Hatred", "Karma", "Vengeance", "Requiem",
    "Oblivion", "Eclipse", "Paradox", "Axiom", "Memento", "Nocturne",
    "YatAsagi", "KoyuneDon", "KesSesini", "TekYedin", "Kacma",
    "YereSerdim", "Agla", "Kirmizi", "KelleAvci", "EzdimSeni",
    "KasabayaDon", "KanDavasi", "OlArtik",
    "LegDichHin", "HeulDoch", "TotMann", "KeineChance", "ZurStadt",
    "BlutRache", "KopfAb", "RennWeg", "DuNoob", "SterbEndlich",
    "KeineGnade", "RoterMann", "TodSicher",
    "ChoraNao", "MorreLogo", "VoltaPraVila", "DeitaAi", "SemChance",
    "TeMatei", "CorreNoob", "Vermelhinho", "TomaEssa", "CaiMorto",
    "SemPiedade", "VaiChorar", "MataMata", "Treta",
    "PeseKato", "Klapse", "FygeNoob", "Pethanes", "KokkinoPK",
    "StoXoma", "Killx", "SkotoseTon", "PisoPoli", "HorIsEleos",
    "PareTa", "TrelosPK", "Ekdikisi",
    "Lezhi", "UmriUzhe", "VGoRod", "BezShansov", "KrasniyPK",
    "PlachNoob", "Poluchi", "Mestnik", "Ubivator", "Begom",
    "NaPol", "BezZhalosti", "KrovZaKrov", "SmertTebe",
    "SlilTebya", "Ganknul", "Nagibator",
];

const OG_SHORT_POOL: &[&str] = &[
    "Vex", "Kael", "Dusk", "Void", "Echo", "Rune", "Seth", "Nyx", "Grim", "Rex",
    "Cole", "Faye", "Zack", "Spike", "Raven", "Zero", "Apex", "Blaze", "Storm",
    "Frost", "Bane", "Fatal", "Toxic", "Swift", "Rogue", "Titan", "Fury", "Brute",
    "Nova", "Volt", "Ash", "Shade", "Wraith", "Cinder", "Flux", "Jinx", "Lynx",
    "Onyx", "Zeal", "Hawk", "Wolf", "Fang", "Rust", "Slag", "Pike", "Gore",
    "Daze", "Mist", "Gloom", "Axel", "Kane", "Blink", "Claw", "Crag", "Crux",
    "Dart", "Dirk", "Drift", "Flint", "Gale", "Haze", "Helm", "Hex", "Iron",
    "Jolt", "Keen", "Loom", "Lurk", "Mace", "Nox", "Rift", "Rook", "Scab",
    "Scar", "Scythe", "Shank", "Skulk", "Sleet", "Spur", "Vail", "Vane", "Veil",
    "Vow", "Warp", "Wick", "Wisp", "Wrack", "Nero", "Snake", "Sith", "Jedi",
    "Thrall", "Grom",
    "GOOO", "BOOM", "OMG", "WTF", "WUT", "BRRR", "ZERG", "KEK", "LUL", "PFF", "LOL",
    "Efe", "Bora", "Kaan", "Mert", "Alp", "Ayaz", "Sarp", "Ozan",
    "Kurt", "Bozkir", "Alev", "Yaman", "Tufan", "Yigit", "Kuzgun",
    "Kilic", "Pars", "Eren", "Baran", "AresTR",
    "Klaus", "Fritz", "Wolfi", "Hans", "Ulf", "Rolf", "Jager",
    "Sturm", "Blitz", "Nebel", "Rabe", "Eis", "Glut", "Faust",
    "Krieg", "Zorn", "Dolch", "Falke", "Wulf", "Klinge",
    "Zeca", "Beto", "Nando", "Tiao", "Dudu", "Guto", "Japa",
    "Brabo", "Loko", "Fera", "Raiva", "Fogo", "Gelo", "Lobo",
    "Corvo", "Touro", "Onca", "Trovao", "Sombra", "Maluco",
    "Nikos", "Giorgos", "Tasos", "Kostas", "Sakis", "Makis", "Akis",
    "Fotis", "Skia", "Fidi", "Lykos", "Aetos", "Floga", "Pagos",
    "Nyxta", "Thira", "Vraxos", "Mavro", "Trelos", "Krios",
    "Vlad", "Sasha", "Misha", "Dima", "Yura", "Kolya", "Slava",
    "Volk", "Voron", "Grom", "Moroz", "Ogon", "Ten", "Bes",
    "Zver", "Klyk", "Buran", "Voin", "Rusak", "Koshei", "Vihor",
    "Kaban", "Sokol", "Bars", "Grad",
];

const MEMES_POOL: &[&str] = &[
    "Error404", "NotAnNPC", "AltF4", "WoWSux", "NEO", "AFK", "BRB", "ReLoaD",
    "NoobKiller", "Pwned", "Owned", "UGotPwned", "CtrlAltDel", "FakeNPC",
    "NotABot", "LeeroyJenkins", "ChuckNorris", "Norris", "Roflcopter",
    "Lollerskates", "Haxxor", "H4x0r", "Imba", "EpicFail", "Failboat",
    "UMad", "QQmore", "QQ", "PewPew", "PewPewPew", "BoomHeadshot", "OneShot",
    "CritHappens", "CritMachine", "CritOrDie", "MissMe", "DodgeThis", "NerfMe",
    "NerfThis", "DeleteSystem32", "BuffMe", "ImbaNoob",
    "AnanZaa", "LagVar", "KoptuLan", "CafeNet", "PcDondu", "NoobLa",
    "AgaBuff", "KankaRes", "CikGir", "AltF4TR",
    "KartoffelPC", "LaggMeister", "KeksDose", "HauAbNoob", "MuttiRuft",
    "KeinMana", "BuffBitte", "KellerKind",
    "HueHueBR", "MorreNoob", "Kkkkkkk", "NetCaiu", "MaeChamou",
    "SemMana", "BuffAe", "LanHouse",
    "ElaRe", "TiLesRe", "PameNoob", "ManaTelos", "Kafeneio",
    "MalakaLag", "DoseBuff",
    "PrivetNoob", "MamaZovet", "InetUpal", "DavaiBuff", "NetMana",
    "Ololo", "PatsanRes", "YaAFK", "NuPogodi", "jajajaja", "axaxax",
];

const POP_CULTURE_POOL: &[&str] = &[
    "LinkinPark", "Metallica", "Nightwish", "Nirvana", "Manson", "Ozzy", "Cobain",
    "Hellsing", "Alucard", "Griffith", "Itachi", "Sasuke", "Akatsuki", "Kira",
    "Shinigami", "Bankai", "Zangetsu", "Aizen", "Byakuya", "Gaara", "Kakashi",
    "Jiraiya", "Orochimaru", "Sephiroth", "Vincent", "Cloud", "Squall", "Dante",
    "Vergil", "Raiden", "Solidus", "Revan", "Illidan", "Arthas", "Kaelthas",
    "Malfurion", "Kelthuzad", "Diablo", "Sawyer", "Lestat", "Spawn", "Kenshin", "Inuyasha",
    "PolatAlemdar", "Memati", "Abdulhey", "KaraMurat", "TarkanTR",
    "CuneytArkin", "DeliYurek", "Karahanli", "Kurtlar",
    "Rammstein", "TillLinde", "Siegfried", "Hagen", "Wotan",
    "Nibelung", "FaustDE", "Krabat",
    "CapitaoNasc", "TropaElite", "Cangaceiro", "Lampiao", "Curupira",
    "Saci", "Boitata", "Sepultura", "AngraBR",
    "Leonidas", "Spartakos", "Achilleas", "Odysseas", "Herkules",
    "HadesGR", "ZeusGR", "AresGR",
    "Bogatyr", "Dobrynya", "IlyaMurom", "Koschei", "BabaYaga",
    "Perun", "Veles", "Ruslan", "Sadko",
];

/// Normalized character metadata used to select a thematic nickname pool.
#[derive(Debug, Clone, Copy, Default)]
pub struct BotNameBase<'a> {
    pub class_id: f64,
    pub race_is_dwarf: bool,
    pub role_lower: &'a str,
    pub service_crafter: bool,
}

#[inline]
fn js_to_uint32(v: f64) -> u32 {
    if !v.is_finite() || v == 0.0 {
        return 0;
    }
    let truncated = v.trunc();
    let modulo = truncated % 4_294_967_296.0;
    let nonneg = if modulo < 0.0 {
        modulo + 4_294_967_296.0
    } else {
        modulo
    };
    nonneg as u32
}

#[inline]
fn hash_u32(val: f64) -> u32 {
    let mut h = js_to_uint32(val) ^ 0x9e3779b9;
    h = (h ^ (h >> 16)).wrapping_mul(0x85ebca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2ae35);
    h ^ (h >> 16)
}

#[inline]
fn seeded_category(seed: u32, values: &[&'static str]) -> &'static str {
    values[((seed >> 3) as usize) % values.len()]
}

#[inline]
fn exact_class_id(class_id: f64) -> Option<i32> {
    if class_id.is_finite() && class_id.fract() == 0.0 && (0.0..=255.0).contains(&class_id) {
        Some(class_id as i32)
    } else {
        None
    }
}

/// Resolves the preferred pool category for a character descriptor, or `None` for generic pools.
pub fn resolve_category(base: Option<&BotNameBase<'_>>, seed: f64) -> Option<&'static str> {
    let base = base?;
    let seed_u32 = js_to_uint32(seed);
    let cid = exact_class_id(base.class_id);
    let role = base.role_lower;
    let is_dwarf =
        base.race_is_dwarf || matches!(cid, Some(53 | 54 | 55 | 56 | 57 | 117 | 118));
    let is_vendor = base.service_crafter || role == "crafter" || role == "vendor";

    if is_vendor && is_dwarf {
        return Some("vendor");
    }
    if is_dwarf {
        return Some("dwarf");
    }

    match cid {
        Some(7 | 22 | 35) => return Some(seeded_category(seed_u32, &["dagger", "archer"])),
        Some(8 | 23 | 36 | 93 | 101 | 108) => return Some("dagger"),
        Some(9 | 24 | 37 | 92 | 102 | 109) => return Some("archer"),
        Some(10 | 25 | 38) => return Some(seeded_category(seed_u32, &["mage", "buffer"])),
        Some(11 | 12 | 13 | 14 | 26 | 27 | 28 | 39 | 40 | 41 | 94 | 95 | 96 | 103 | 104 | 110 | 111) => {
            return Some("mage")
        }
        Some(4 | 5 | 6 | 19 | 20 | 32 | 33 | 90 | 91 | 99 | 106) => return Some("tank"),
        Some(15 | 16 | 17 | 29 | 30 | 42 | 43 | 49 | 50 | 51 | 52 | 97 | 98 | 105 | 112 | 115 | 116) => {
            return Some("buffer")
        }
        _ if role == "buffer" => return Some("buffer"),
        Some(21 | 34 | 100 | 107) => return Some("dancer"),
        Some(0) => {
            return Some(seeded_category(
                seed_u32,
                &["dagger", "archer", "tank", "melee"],
            ))
        }
        Some(18 | 31) => {
            return Some(seeded_category(
                seed_u32,
                &["dagger", "archer", "tank", "dancer", "melee"],
            ))
        }
        Some(1 | 2 | 3 | 44 | 45 | 46 | 47 | 48 | 88 | 89) => return Some("melee"),
        _ => {}
    }

    if role == "dps" {
        return Some(seeded_category(
            seed_u32,
            &["dagger", "archer", "tank", "dancer", "melee"],
        ));
    }

    None
}

fn pool_by_key(key: &str) -> &'static [&'static str] {
    match key {
        "vendor" => VENDOR_POOL,
        "dwarf" => DWARF_POOL,
        "dagger" => DAGGER_POOL,
        "archer" => ARCHER_POOL,
        "mage" => MAGE_POOL,
        "tank" => TANK_POOL,
        "buffer" => BUFFER_POOL,
        "melee" => MELEE_POOL,
        "dancer" => DANCER_POOL,
        "ogShort" => OG_SHORT_POOL,
        "pvp" => PVP_POOL,
        "memes" => MEMES_POOL,
        "popCulture" => POP_CULTURE_POOL,
        _ => OG_SHORT_POOL,
    }
}

fn select_pool_key(seed: u32, base: Option<&BotNameBase<'_>>) -> &'static str {
    let category = resolve_category(base, f64::from(seed));
    if category == Some("vendor") {
        return "vendor";
    }
    let roll = seed % 100;
    if let Some(cat) = category {
        if roll < 45 {
            return cat;
        }
    }
    if roll < 65 {
        "ogShort"
    } else if roll < 80 {
        "pvp"
    } else if roll < 90 {
        "memes"
    } else {
        "popCulture"
    }
}

/// Returns the selected pool key for `index` and `base`.
pub fn pool_key_for(index: f64, base: Option<&BotNameBase<'_>>) -> &'static str {
    let seed = hash_u32(index);
    select_pool_key(seed, base)
}

#[inline]
fn leet_replacement(b: u8) -> Option<u8> {
    match b {
        b'e' | b'E' => Some(b'3'),
        b'i' | b'I' => Some(b'1'),
        b'o' | b'O' => Some(b'0'),
        b'a' | b'A' => Some(b'4'),
        _ => None,
    }
}

fn apply_leet(text: &str, seed: u32) -> String {
    let bytes = text.as_bytes();
    if (seed % 100) >= 6 || bytes.iter().any(|b| b.is_ascii_digit()) {
        return text.to_owned();
    }

    let mut eligible: Vec<usize> = bytes
        .iter()
        .enumerate()
        .filter_map(|(idx, &b)| leet_replacement(b).map(|_| idx))
        .collect();

    if eligible.is_empty() {
        return text.to_owned();
    }

    let count_roll = (seed >> 6) % 100;
    let mut target_count = 1usize;
    if count_roll < 25 && eligible.len() >= 2 {
        target_count = 2;
    }
    if count_roll < 5 && eligible.len() >= 3 {
        target_count = 3;
    }

    let mut out = bytes.to_vec();
    for i in 0..target_count {
        if eligible.is_empty() {
            break;
        }
        let pick_idx = ((seed >> (8 + i * 5)) as usize) % eligible.len();
        let char_idx = eligible.remove(pick_idx);
        if let Some(repl) = leet_replacement(out[char_idx]) {
            out[char_idx] = repl;
        }
    }

    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

fn apply_casing(text: &str, seed: u32) -> String {
    let style_roll = (seed >> 11) % 100;

    if style_roll < 12 && text.len() <= 7 {
        return text.to_ascii_uppercase();
    }
    if (12..22).contains(&style_roll) {
        return text.to_ascii_lowercase();
    }

    if (22..40).contains(&style_roll) {
        let bytes = text.as_bytes();
        // Matches `text.split(/(?=[A-Z])/)` for ASCII: any uppercase byte at index >= 1 splits.
        let split_at = bytes
            .get(1..)
            .and_then(|tail| tail.iter().position(|b| b.is_ascii_uppercase()))
            .map(|pos| pos + 1);
        let cut = match split_at {
            Some(idx) => idx,
            None => (bytes.len() / 2).clamp(2, 3).min(bytes.len()),
        };
        let mut out = Vec::with_capacity(bytes.len());
        for &b in &bytes[..cut] {
            out.push(b.to_ascii_uppercase());
        }
        for &b in &bytes[cut..] {
            out.push(b.to_ascii_lowercase());
        }
        return String::from_utf8(out).unwrap_or_else(|_| text.to_owned());
    }

    if (40..55).contains(&style_roll) {
        let mut out = Vec::with_capacity(text.len());
        for (i, &b) in text.as_bytes().iter().enumerate() {
            let bit = (seed >> (i % 24)) & 1;
            out.push(if bit != 0 {
                b.to_ascii_uppercase()
            } else {
                b.to_ascii_lowercase()
            });
        }
        return String::from_utf8(out).unwrap_or_else(|_| text.to_owned());
    }

    text.to_owned()
}

fn apply_framing(text: &str, seed: u32) -> String {
    let frame_roll = (seed >> 19) % 100;

    if frame_roll == 0 {
        if text.len() + 4 <= 16 {
            return format!("xX{text}Xx");
        }
        return text.to_owned();
    }
    if frame_roll == 1 {
        if text.len() + 4 <= 16 {
            return format!("oO{text}Oo");
        }
        return text.to_owned();
    }
    if frame_roll == 2 && (seed & 1) != 0 {
        let framed = if text.len() <= 8 {
            format!("xXx_{text}_xXx")
        } else {
            format!("xXx{text}xXx")
        };
        if framed.len() <= 16 {
            return framed;
        }
        return text.to_owned();
    }

    text.to_owned()
}

/// Generates a deterministic 4-16 ASCII C4-era nickname for `index` and optional `base`.
pub fn name_for(index: f64, base: Option<&BotNameBase<'_>>) -> String {
    let seed = hash_u32(index);
    let pool_key = select_pool_key(seed, base);
    let pool = pool_by_key(pool_key);
    let base_name = pool[((seed >> 8) as usize) % pool.len()];

    let mut processed = apply_leet(base_name, seed);
    processed = apply_casing(&processed, seed);
    processed = apply_framing(&processed, seed);

    if processed.len() > 16 {
        processed.truncate(16);
    }
    while processed.len() < 4 {
        processed.push('x');
    }

    processed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn base_with_class(class_id: f64) -> BotNameBase<'static> {
        BotNameBase {
            class_id,
            race_is_dwarf: false,
            role_lower: "",
            service_crafter: false,
        }
    }

    #[test]
    fn all_pools_are_valid_ascii_and_expected_counts() {
        let pools: &[(&str, &[&str], usize)] = &[
            ("vendor", VENDOR_POOL, 260),
            ("dwarf", DWARF_POOL, 113),
            ("dagger", DAGGER_POOL, 125),
            ("archer", ARCHER_POOL, 108),
            ("mage", MAGE_POOL, 114),
            ("tank", TANK_POOL, 100),
            ("buffer", BUFFER_POOL, 97),
            ("melee", MELEE_POOL, 92),
            ("dancer", DANCER_POOL, 73),
            ("pvp", PVP_POOL, 137),
            ("ogShort", OG_SHORT_POOL, 209),
            ("memes", MEMES_POOL, 86),
            ("popCulture", POP_CULTURE_POOL, 86),
        ];

        for &(label, pool, expected_len) in pools {
            assert_eq!(pool.len(), expected_len, "pool {label} length mismatch");
            for &entry in pool {
                assert!(
                    !entry.is_empty() && entry.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                    "invalid ASCII entry {entry} in {label}"
                );
            }
        }
    }

    #[test]
    fn golden_vectors_match_original_js_exact() {
        let vendor_base = BotNameBase {
            class_id: 53.0,
            race_is_dwarf: true,
            role_lower: "crafter",
            service_crafter: true,
        };
        assert_eq!(resolve_category(None, 0.0), None);
        assert_eq!(resolve_category(Some(&vendor_base), 0.0), Some("vendor"));
        assert_eq!(resolve_category(Some(&base_with_class(54.0)), 0.0), Some("dwarf"));
        assert_eq!(resolve_category(Some(&base_with_class(7.0)), 0.0), Some("dagger"));
        assert_eq!(resolve_category(Some(&base_with_class(7.0)), 8.0), Some("archer"));
        assert_eq!(resolve_category(Some(&base_with_class(10.0)), 0.0), Some("mage"));
        assert_eq!(resolve_category(Some(&base_with_class(10.0)), 8.0), Some("buffer"));
        assert_eq!(resolve_category(Some(&base_with_class(0.0)), 0.0), Some("dagger"));
        assert_eq!(resolve_category(Some(&base_with_class(0.0)), 8.0), Some("archer"));
        assert_eq!(resolve_category(Some(&base_with_class(f64::NAN)), 0.0), None);

        assert_eq!(name_for(0.0, None), "MALUCO");
        assert_eq!(pool_key_for(0.0, None), "ogShort");
        assert_eq!(name_for(1.0, None), "Lestat");
        assert_eq!(pool_key_for(1.0, None), "popCulture");
        assert_eq!(name_for(2.0, None), "WTFx");
        assert_eq!(name_for(3.0, None), "EReN");
        assert_eq!(name_for(5.0, None), "xXOutplayXx");
        assert_eq!(name_for(7.0, None), "ZurStadt");
        assert_eq!(name_for(16.0, None), "BLitz");
        assert_eq!(name_for(19.0, None), "nikos");
        assert_eq!(name_for(21.0, None), "3REN");
        assert_eq!(name_for(83.0, None), "oOALUCARDOo");
        assert_eq!(name_for(278.0, None), "xXx_HAXxor_xXx");
        assert_eq!(name_for(-1.0, None), "xXvaneXx");
        assert_eq!(name_for(1765728820000.0, None), "TOURO");
        assert_eq!(name_for(f64::NAN, None), "MALUCO");
        assert_eq!(name_for(f64::INFINITY, None), "MALUCO");
        assert_eq!(name_for(-0.0, None), "MALUCO");

        assert_eq!(name_for(0.0, Some(&vendor_base)), "CheapCraft");
        assert_eq!(pool_key_for(0.0, Some(&vendor_base)), "vendor");
        assert_eq!(name_for(4.0, Some(&base_with_class(8.0))), "Ruckstich");
        assert_eq!(pool_key_for(4.0, Some(&base_with_class(8.0))), "dagger");
        assert_eq!(name_for(4.0, Some(&base_with_class(53.0))), "SPOILME");
        assert_eq!(pool_key_for(4.0, Some(&base_with_class(53.0))), "dwarf");
        assert_eq!(name_for(8.0, Some(&base_with_class(53.0))), "Gobekli");
        assert_eq!(name_for(9.0, None), "IMBA");
        assert_eq!(pool_key_for(9.0, None), "memes");
        assert_eq!(name_for(12.0, Some(&base_with_class(8.0))), "BehInDyoU");
        assert_eq!(name_for(12.0, Some(&base_with_class(53.0))), "StoUt");
        assert_eq!(name_for(13.0, None), "RiOT");
    }

    #[test]
    fn strict_bounds_determinism_and_pool_coverage() {
        let mut seen_names = HashSet::new();
        let mut seen_pools = HashSet::new();
        let sample_bases = [
            None,
            Some(BotNameBase {
                class_id: 53.0,
                race_is_dwarf: true,
                role_lower: "crafter",
                service_crafter: true,
            }),
            Some(base_with_class(53.0)),
            Some(base_with_class(8.0)),
            Some(base_with_class(9.0)),
            Some(base_with_class(12.0)),
            Some(base_with_class(4.0)),
            Some(base_with_class(16.0)),
            Some(base_with_class(2.0)),
            Some(base_with_class(21.0)),
        ];

        for (bi, base) in sample_bases.iter().enumerate() {
            for idx in 0..600 {
                let fidx = f64::from(idx + (bi as i32) * 1000);
                let name = name_for(fidx, base.as_ref());
                assert_eq!(name, name_for(fidx, base.as_ref()));
                assert!(
                    (4..=16).contains(&name.len()),
                    "out of bounds length for {name} (len={})",
                    name.len()
                );
                assert!(
                    name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                    "non client-safe ASCII name: {name}"
                );
                seen_names.insert(name.to_ascii_lowercase());
                seen_pools.insert(pool_key_for(fidx, base.as_ref()));
            }
        }

        assert_eq!(seen_pools.len(), 13, "expected all 13 pools to be hit");
        assert!(seen_names.len() > 700, "expected rich name variety");
    }
}
