//! Named data versions and conversion boundaries from the Canvas version registry.

use std::{collections::BTreeMap, sync::LazyLock};

pub type EncodedVersion = i64;

pub const fn encode_version(major: i32, step: i32) -> EncodedVersion {
    ((major as i64) << 16) | ((step as i64) & 0xffff)
}

pub const fn major_version(version: EncodedVersion) -> i32 {
    (version >> 16) as i32
}

pub const fn version_step(version: EncodedVersion) -> u16 {
    version as u16
}

pub const fn end_of_version(major: i32) -> EncodedVersion {
    encode_version(major, i32::MAX)
}

macro_rules! named_versions {
    ($($name:ident = $version:literal;)*) => {
        $(pub const $name: i32 = $version;)*
        const NAMED: &[(i32, &str)] = &[$(($name, stringify!($name))),*];
    }
}

named_versions! {
    V15W32A = 100;
    V15W32B = 103;
    V15W32C = 104;
    V15W33A = 111;
    V15W33B = 111;
    V15W33C = 112;
    V15W34A = 114;
    V15W34B = 115;
    V15W34C = 116;
    V15W34D = 117;
    V15W35A = 118;
    V15W35B = 119;
    V15W35C = 120;
    V15W35D = 121;
    V15W35E = 122;
    V15W36A = 123;
    V15W36B = 124;
    V15W36C = 125;
    V15W36D = 126;
    V15W37A = 127;
    V15W38A = 128;
    V15W38B = 129;
    V15W39A = 130;
    V15W39B = 131;
    V15W39C = 132;
    V15W40A = 133;
    V15W40B = 134;
    V15W41A = 136;
    V15W41B = 137;
    V15W42A = 138;
    V15W43A = 139;
    V15W43B = 140;
    V15W43C = 141;
    V15W44A = 142;
    V15W44B = 143;
    V15W45A = 145;
    V15W46A = 146;
    V15W47A = 148;
    V15W47B = 149;
    V15W47C = 150;
    V15W49A = 151;
    V15W49B = 152;
    V15W50A = 153;
    V15W51A = 154;
    V15W51B = 155;
    V16W02A = 156;
    V16W03A = 157;
    V16W04A = 158;
    V16W05A = 159;
    V16W05B = 160;
    V16W06A = 161;
    V16W07A = 162;
    V16W07B = 163;
    V1_9_PRE1 = 164;
    V1_9_PRE2 = 165;
    V1_9_PRE3 = 167;
    V1_9_PRE4 = 168;
    V1_9 = 169;
    V1_9_1_PRE1 = 170;
    V1_9_1_PRE2 = 171;
    V1_9_1_PRE3 = 172;
    V1_9_1 = 175;
    V1_9_2 = 176;
    V16W14A = 177;
    V16W15A = 178;
    V16W15B = 179;
    V1_9_3_PRE1 = 180;
    V1_9_3_PRE2 = 181;
    V1_9_3_PRE3 = 182;
    V1_9_3 = 183;
    V1_9_4 = 184;
    V16W20A = 501;
    V16W21A = 503;
    V16W21B = 504;
    V1_10_PRE1 = 506;
    V1_10_PRE2 = 507;
    V1_10 = 510;
    V1_10_1 = 511;
    V1_10_2 = 512;
    V16W32A = 800;
    V16W32B = 801;
    V16W33A = 802;
    V16W35A = 803;
    V16W36A = 805;
    V16W38A = 807;
    V16W39A = 809;
    V16W39B = 811;
    V16W39C = 812;
    V16W40A = 813;
    V16W41A = 814;
    V16W42A = 815;
    V16W43A = 816;
    V16W44A = 817;
    V1_11_PRE1 = 818;
    V1_11 = 819;
    V16W50A = 920;
    V1_11_1 = 921;
    V1_11_2 = 922;
    V17W06A = 1022;
    V17W13A = 1122;
    V17W13B = 1123;
    V17W14A = 1124;
    V17W15A = 1125;
    V17W16A = 1126;
    V17W16B = 1127;
    V17W17A = 1128;
    V17W17B = 1129;
    V17W18A = 1130;
    V17W18B = 1131;
    V1_12_PRE1 = 1132;
    V1_12_PRE2 = 1133;
    V1_12_PRE3 = 1134;
    V1_12_PRE4 = 1135;
    V1_12_PRE5 = 1136;
    V1_12_PRE6 = 1137;
    V1_12_PRE7 = 1138;
    V1_12 = 1139;
    V17W31A = 1239;
    V1_12_1_PRE1 = 1240;
    V1_12_1 = 1241;
    V1_12_2_PRE1 = 1341;
    V1_12_2_PRE2 = 1342;
    V1_12_2 = 1343;
    V17W43A = 1444;
    V17W43B = 1445;
    V17W45A = 1447;
    V17W45B = 1448;
    V17W46A = 1449;
    V17W47A = 1451;
    V17W47B = 1452;
    V17W48A = 1453;
    V17W49A = 1454;
    V17W49B = 1455;
    V17W50A = 1457;
    V18W01A = 1459;
    V18W02A = 1461;
    V18W03A = 1462;
    V18W03B = 1463;
    V18W05A = 1464;
    V18W06A = 1466;
    V18W07A = 1467;
    V18W07B = 1468;
    V18W07C = 1469;
    V18W08A = 1470;
    V18W08B = 1471;
    V18W09A = 1472;
    V18W10A = 1473;
    V18W10B = 1474;
    V18W10C = 1476;
    V18W10D = 1477;
    V18W11A = 1478;
    V18W14A = 1479;
    V18W14B = 1481;
    V18W15A = 1482;
    V18W16A = 1483;
    V18W19A = 1484;
    V18W19B = 1485;
    V18W20A = 1489;
    V18W20B = 1491;
    V18W20C = 1493;
    V18W21A = 1495;
    V18W21B = 1496;
    V18W22A = 1497;
    V18W22B = 1498;
    V18W22C = 1499;
    V1_13_PRE1 = 1501;
    V1_13_PRE2 = 1502;
    V1_13_PRE3 = 1503;
    V1_13_PRE4 = 1504;
    V1_13_PRE5 = 1511;
    V1_13_PRE6 = 1512;
    V1_13_PRE7 = 1513;
    V1_13_PRE8 = 1516;
    V1_13_PRE9 = 1517;
    V1_13_PRE10 = 1518;
    V1_13 = 1519;
    V18W30A = 1620;
    V18W30B = 1621;
    V18W31A = 1622;
    V18W32A = 1623;
    V18W33A = 1625;
    V1_13_1_PRE1 = 1626;
    V1_13_1_PRE2 = 1627;
    V1_13_1 = 1628;
    V1_13_2_PRE1 = 1629;
    V1_13_2_PRE2 = 1630;
    V1_13_2 = 1631;
    V18W43A = 1901;
    V18W43B = 1902;
    V18W43C = 1903;
    V18W44A = 1907;
    V18W45A = 1908;
    V18W46A = 1910;
    V18W47A = 1912;
    V18W47B = 1913;
    V18W48A = 1914;
    V18W48B = 1915;
    V18W49A = 1916;
    V18W50A = 1919;
    V19W02A = 1921;
    V19W03A = 1922;
    V19W03B = 1923;
    V19W03C = 1924;
    V19W04A = 1926;
    V19W04B = 1927;
    V19W05A = 1930;
    V19W06A = 1931;
    V19W07A = 1932;
    V19W08A = 1933;
    V19W08B = 1934;
    V19W09A = 1935;
    V19W11A = 1937;
    V19W11B = 1938;
    V19W12A = 1940;
    V19W12B = 1941;
    V19W13A = 1942;
    V19W13B = 1943;
    V19W14A = 1944;
    V19W14B = 1945;
    V1_14_PRE1 = 1947;
    V1_14_PRE2 = 1948;
    V1_14_PRE3 = 1949;
    V1_14_PRE4 = 1950;
    V1_14_PRE5 = 1951;
    V1_14 = 1952;
    V1_14_1_PRE1 = 1955;
    V1_14_1_PRE2 = 1956;
    V1_14_1 = 1957;
    V1_14_2_PRE1 = 1958;
    V1_14_2_PRE2 = 1959;
    V1_14_2_PRE3 = 1960;
    V1_14_2_PRE4 = 1962;
    V1_14_2 = 1963;
    V1_14_3_PRE1 = 1964;
    V1_14_3_PRE2 = 1965;
    V1_14_3_PRE3 = 1966;
    V1_14_3_PRE4 = 1967;
    V1_14_3 = 1968;
    V1_14_4_PRE1 = 1969;
    V1_14_4_PRE2 = 1970;
    V1_14_4_PRE3 = 1971;
    V1_14_4_PRE4 = 1972;
    V1_14_4_PRE5 = 1973;
    V1_14_4_PRE6 = 1974;
    V1_14_4_PRE7 = 1975;
    V1_14_4 = 1976;
    V19W34A = 2200;
    V19W35A = 2201;
    V19W36A = 2203;
    V19W37A = 2204;
    V19W38A = 2205;
    V19W38B = 2206;
    V19W39A = 2207;
    V19W40A = 2208;
    V19W41A = 2210;
    V19W42A = 2212;
    V19W44A = 2213;
    V19W45A = 2214;
    V19W45B = 2215;
    V19W46A = 2216;
    V19W46B = 2217;
    V1_15_PRE1 = 2218;
    V1_15_PRE2 = 2219;
    V1_15_PRE3 = 2220;
    V1_15_PRE4 = 2221;
    V1_15_PRE5 = 2222;
    V1_15_PRE6 = 2223;
    V1_15_PRE7 = 2224;
    V1_15 = 2225;
    V1_15_1_PRE1 = 2226;
    V1_15_1 = 2227;
    V1_15_2_PRE1 = 2228;
    V1_15_2_PRE2 = 2229;
    V1_15_2 = 2230;
    V20W06A = 2504;
    V20W07A = 2506;
    V20W08A = 2507;
    V20W09A = 2510;
    V20W10A = 2512;
    V20W11A = 2513;
    V20W12A = 2515;
    V20W13A = 2520;
    V20W13B = 2521;
    V20W14A = 2524;
    V20W15A = 2525;
    V20W16A = 2526;
    V20W17A = 2529;
    V20W18A = 2532;
    V20W19A = 2534;
    V20W20A = 2536;
    V20W20B = 2537;
    V20W21A = 2554;
    V20W22A = 2555;
    V1_16_PRE1 = 2556;
    V1_16_PRE2 = 2557;
    V1_16_PRE3 = 2559;
    V1_16_PRE4 = 2560;
    V1_16_PRE5 = 2561;
    V1_16_PRE6 = 2562;
    V1_16_PRE7 = 2563;
    V1_16_PRE8 = 2564;
    V1_16_RC1 = 2565;
    V1_16 = 2566;
    V1_16_1 = 2567;
    V20W27A = 2569;
    V20W28A = 2570;
    V20W29A = 2571;
    V20W30A = 2572;
    V1_16_2_PRE1 = 2573;
    V1_16_2_PRE2 = 2574;
    V1_16_2_PRE3 = 2575;
    V1_16_2_RC1 = 2576;
    V1_16_2_RC2 = 2577;
    V1_16_2 = 2578;
    V1_16_3_RC1 = 2579;
    V1_16_3 = 2580;
    V1_16_4_PRE1 = 2581;
    V1_16_4_PRE2 = 2582;
    V1_16_4_RC1 = 2583;
    V1_16_4 = 2584;
    V1_16_5_RC1 = 2585;
    V1_16_5 = 2586;
    V20W45A = 2681;
    V20W46A = 2682;
    V20W48A = 2683;
    V20W49A = 2685;
    V20W51A = 2687;
    V21W03A = 2689;
    V21W05A = 2690;
    V21W05B = 2692;
    V21W06A = 2694;
    V21W07A = 2695;
    V21W08A = 2697;
    V21W08B = 2698;
    V21W10A = 2699;
    V21W11A = 2703;
    V21W13A = 2705;
    V21W14A = 2706;
    V21W15A = 2709;
    V21W16A = 2711;
    V21W17A = 2712;
    V21W18A = 2713;
    V21W19A = 2714;
    V21W20A = 2715;
    V1_17_PRE1 = 2716;
    V1_17_PRE2 = 2718;
    V1_17_PRE3 = 2719;
    V1_17_PRE4 = 2720;
    V1_17_PRE5 = 2721;
    V1_17_RC1 = 2722;
    V1_17_RC2 = 2723;
    V1_17 = 2724;
    V1_17_1_PRE1 = 2725;
    V1_17_1_PRE2 = 2726;
    V1_17_1_PRE3 = 2727;
    V1_17_1_RC1 = 2728;
    V1_17_1_RC2 = 2729;
    V1_17_1 = 2730;
    V21W37A = 2834;
    V21W38A = 2835;
    V21W39A = 2836;
    V21W40A = 2838;
    V21W41A = 2839;
    V21W42A = 2840;
    V21W43A = 2844;
    V21W44A = 2845;
    V1_18_PRE1 = 2847;
    V1_18_PRE2 = 2848;
    V1_18_PRE3 = 2849;
    V1_18_PRE4 = 2850;
    V1_18_PRE5 = 2851;
    V1_18_PRE6 = 2853;
    V1_18_PRE7 = 2854;
    V1_18_PRE8 = 2855;
    V1_18_RC1 = 2856;
    V1_18_RC2 = 2857;
    V1_18_RC3 = 2858;
    V1_18_RC4 = 2859;
    V1_18 = 2860;
    V1_18_1_PRE1 = 2861;
    V1_18_1_RC1 = 2862;
    V1_18_1_RC2 = 2863;
    V1_18_1_RC3 = 2864;
    V1_18_1 = 2865;
    V22W03A = 2966;
    V22W05A = 2967;
    V22W06A = 2968;
    V22W07A = 2969;
    V1_18_2_PRE1 = 2971;
    V1_18_2_PRE2 = 2972;
    V1_18_2_PRE3 = 2973;
    V1_18_2_RC1 = 2974;
    V1_18_2 = 2975;
    V22W11A = 3080;
    V22W12A = 3082;
    V22W13A = 3085;
    V22W14A = 3088;
    V22W15A = 3089;
    V22W16A = 3091;
    V22W16B = 3092;
    V22W17A = 3093;
    V22W18A = 3095;
    V22W19A = 3096;
    V1_19_PRE1 = 3098;
    V1_19_PRE2 = 3099;
    V1_19_PRE3 = 3100;
    V1_19_PRE4 = 3101;
    V1_19_PRE5 = 3102;
    V1_19_RC1 = 3103;
    V1_19_RC2 = 3104;
    V1_19 = 3105;
    V22W24A = 3106;
    V1_19_1_PRE1 = 3107;
    V1_19_1_RC1 = 3109;
    V1_19_1_PRE2 = 3110;
    V1_19_1_PRE3 = 3111;
    V1_19_1_PRE4 = 3112;
    V1_19_1_PRE5 = 3113;
    V1_19_1_PRE6 = 3114;
    V1_19_1_RC2 = 3115;
    V1_19_1_RC3 = 3116;
    V1_19_1 = 3117;
    V1_19_2_RC1 = 3118;
    V1_19_2_RC2 = 3119;
    V1_19_2 = 3120;
    V22W42A = 3205;
    V22W43A = 3206;
    V22W44A = 3207;
    V22W45A = 3208;
    V22W46A = 3210;
    V1_19_3_PRE1 = 3211;
    V1_19_3_PRE2 = 3212;
    V1_19_3_PRE3 = 3213;
    V1_19_3_RC1 = 3215;
    V1_19_3 = 3218;
    V23W03A = 3320;
    V23W04A = 3321;
    V23W05A = 3323;
    V23W06A = 3326;
    V23W07A = 3329;
    V1_19_4_PRE1 = 3330;
    V1_19_4_PRE2 = 3331;
    V1_19_4_PRE3 = 3332;
    V1_19_4_PRE4 = 3333;
    V1_19_4_RC1 = 3334;
    V1_19_4_RC2 = 3335;
    V1_19_4_RC3 = 3336;
    V1_19_4 = 3337;
    V23W12A = 3442;
    V23W13A = 3443;
    V23W14A = 3445;
    V23W16A = 3449;
    V23W17A = 3452;
    V23W19A = 3453;
    V1_20_PRE1 = 3454;
    V1_20_PRE2 = 3455;
    V1_20_PRE3 = 3456;
    V1_20_PRE4 = 3457;
    V1_20_PRE5 = 3458;
    V1_20_PRE6 = 3460;
    V1_20_PRE7 = 3461;
    V1_20_RC1 = 3462;
    V1_20 = 3463;
    V1_20_1_RC1 = 3464;
    V1_20_1 = 3465;
    V23W31A = 3567;
    V23W32A = 3569;
    V23W33A = 3570;
    V23W35A = 3571;
    V1_20_2_PRE1 = 3572;
    V1_20_2_PRE2 = 3573;
    V1_20_2_PRE3 = 3574;
    V1_20_2_PRE4 = 3575;
    V1_20_2_RC1 = 3576;
    V1_20_2_RC2 = 3577;
    V1_20_2 = 3578;
    V23W40A = 3679;
    V23W41A = 3681;
    V23W42A = 3684;
    V23W43A = 3686;
    V23W43B = 3687;
    V23W44A = 3688;
    V23W45A = 3690;
    V23W46A = 3691;
    V1_20_3_PRE1 = 3693;
    V1_20_3_PRE2 = 3694;
    V1_20_3_PRE3 = 3695;
    V1_20_3_PRE4 = 3696;
    V1_20_3_RC1 = 3697;
    V1_20_3 = 3698;
    V1_20_4_RC1 = 3699;
    V1_20_4 = 3700;
    V23W51A = 3801;
    V23W51B = 3802;
    V24W03A = 3804;
    V24W03B = 3805;
    V24W04A = 3806;
    V24W05A = 3809;
    V24W05B = 3811;
    V24W06A = 3815;
    V24W07A = 3817;
    V24W09A = 3819;
    V24W10A = 3821;
    V24W11A = 3823;
    V24W12A = 3824;
    V24W13A = 3826;
    V24W14A = 3827;
    V1_20_5_PRE1 = 3829;
    V1_20_5_PRE2 = 3830;
    V1_20_5_PRE3 = 3831;
    V1_20_5_PRE4 = 3832;
    V1_20_5_RC1 = 3834;
    V1_20_5_RC2 = 3835;
    V1_20_5_RC3 = 3836;
    V1_20_5 = 3837;
    V1_20_6_RC1 = 3838;
    V1_20_6 = 3839;
    V24W18A = 3940;
    V24W19A = 3941;
    V24W19B = 3942;
    V24W20A = 3944;
    V24W21A = 3946;
    V24W21B = 3947;
    V1_21_PRE1 = 3948;
    V1_21_PRE2 = 3949;
    V1_21_PRE3 = 3950;
    V1_21_PRE4 = 3951;
    V1_21_RC1 = 3952;
    V1_21 = 3953;
    V1_21_RC = 3954;
    V1_21_1 = 3955;
    V24W33A = 4058;
    V24W34A = 4060;
    V24W35A = 4062;
    V24W36A = 4063;
    V24W37A = 4065;
    V24W38A = 4066;
    V24W39A = 4069;
    V24W40A = 4072;
    V1_21_2_PRE1 = 4073;
    V1_21_2_PRE2 = 4074;
    V1_21_2_PRE3 = 4075;
    V1_21_2_PRE4 = 4076;
    V1_21_2_PRE5 = 4077;
    V1_21_2_RC1 = 4078;
    V1_21_2_RC2 = 4079;
    V1_21_2 = 4080;
    V1_21_3 = 4082;
    V24W44A = 4174;
    V24W45A = 4177;
    V24W46A = 4178;
    V1_21_4_PRE1 = 4179;
    V1_21_4_PRE2 = 4182;
    V1_21_4_PRE3 = 4183;
    V1_21_4_RC1 = 4184;
    V1_21_4_RC2 = 4186;
    V1_21_4_RC3 = 4188;
    V1_21_4 = 4189;
    V25W02A = 4298;
    V25W03A = 4304;
    V25W04A = 4308;
    V25W05A = 4310;
    V25W06A = 4313;
    V25W07A = 4315;
    V25W08A = 4316;
    V25W09A = 4317;
    V25W09B = 4318;
    V25W10A = 4319;
    V1_21_5_PRE1 = 4320;
    V1_21_5_PRE2 = 4321;
    V1_21_5_PRE3 = 4321;
    V1_21_5_RC1 = 4323;
    V1_21_5_RC2 = 4324;
    V1_21_5 = 4325;
    V25W15A = 4422;
    V25W16A = 4423;
    V25W17A = 4425;
    V25W18A = 4426;
    V25W19A = 4427;
    V25W20A = 4428;
    V25W21A = 4429;
    V1_21_6_PRE1 = 4430;
    V1_21_6_PRE2 = 4431;
    V1_21_6_PRE3 = 4432;
    V1_21_6_PRE4 = 4433;
    V1_21_6_RC1 = 4434;
    V1_21_6 = 4435;
    V1_21_7_RC1 = 4436;
    V1_21_7_RC2 = 4437;
    V1_21_7 = 4438;
    V1_21_8_RC1 = 4439;
    V1_21_8 = 4440;
    V25W31A = 4534;
    V25W32A = 4536;
    V25W33A = 4538;
    V25W34A = 4539;
    V25W34B = 4540;
    V25W35A = 4542;
    V25W36A = 4545;
    V25W36B = 4546;
    V25W37A = 4547;
    V1_21_9_PRE1 = 4548;
    V1_21_9_PRE2 = 4550;
    V1_21_9_PRE3 = 4551;
    V1_21_9_PRE4 = 4552;
    V1_21_9_RC1 = 4553;
    V1_21_9 = 4554;
    V1_21_10_RC1 = 4555;
    V1_21_10 = 4556;
    V25W41A = 4653;
    V25W42A = 4654;
    V25W43A = 4655;
    V25W44A = 4659;
    V25W45A = 4660;
    V25W46A = 4662;
    V1_21_11_PRE1 = 4663;
    V1_21_11_PRE2 = 4664;
    V1_21_11_PRE3 = 4665;
    V1_21_11_PRE4 = 4666;
    V1_21_11_PRE5 = 4667;
    V1_21_11_RC1 = 4668;
    V1_21_11_RC2 = 4669;
    V1_21_11_RC3 = 4670;
    V1_21_11 = 4671;
    V26_1_SNAPSHOT1 = 4764;
    V26_1_SNAPSHOT2 = 4765;
    V26_1_SNAPSHOT3 = 4767;
    V26_1_SNAPSHOT4 = 4768;
    V26_1_SNAPSHOT5 = 4770;
    V26_1_SNAPSHOT6 = 4774;
    V26_1_SNAPSHOT7 = 4775;
    V26_1_SNAPSHOT8 = 4776;
    V26_1_SNAPSHOT9 = 4777;
    V26_1_SNAPSHOT10 = 4778;
    V26_1_SNAPSHOT11 = 4779;
    V26_1_PRE1 = 4780;
    V26_1_PRE2 = 4781;
    V26_1_PRE3 = 4782;
    V26_1_RC1 = 4783;
    V26_1_RC2 = 4784;
    V26_1_RC3 = 4785;
    V26_1 = 4786;
    V26_1RC1 = 4787;
    V26_1_1 = 4788;
    V26_1_2 = 4790;
    V26_2_SNAPSHOT1 = 4883;
    V26_2_SNAPSHOT2 = 4884;
    V26_2_SNAPSHOT3 = 4886;
    V26_2_SNAPSHOT4 = 4887;
    V26_2_SNAPSHOT5 = 4889;
    V26_2_SNAPSHOT6 = 4890;
    V26_2_SNAPSHOT7 = 4891;
    V26_2_SNAPSHOT8 = 4893;
    V26_2_PRE1 = 4894;
    V26_2_PRE2 = 4895;
    V26_2_PRE3 = 4896;
    V26_2_PRE4 = 4897;
    V26_2_PRE5 = 4898;
    V26_2_PRE6 = 4900;
    V26_2_RC1 = 4901;
    V26_2_RC2 = 4902;
    V26_2 = 4903;
    V26_3_SNAPSHOT1 = 4998;
    V26_3_SNAPSHOT2 = 4999;
    V26_3_SNAPSHOT3 = 5001;
    V26_3_SNAPSHOT4 = 5003;
    V26_3_SNAPSHOT5 = 5004;
    V26_3_SNAPSHOT6 = 5005;
    V26_3_SNAPSHOT7 = 5009;
    V26_3_SNAPSHOT8 = 5010;
    V26_3_SNAPSHOT9 = 5011;
    V26_3_SNAPSHOT10 = 5015;
    V26_3_PRE1 = 5017;
    V26_3_PRE2 = 5018;
    V26_3_PRE3 = 5019;
    V26_3_RC1 = 5020;
    V26_3_RC2 = 5021;
    V26_3_RC3 = 5022;
    V26_3 = 5023;
}

pub const V5016: i32 = 5016;
pub const V5023: i32 = V26_3;
pub const CURRENT_VERSION: i32 = V26_3;
pub const MIN_VERSION: i32 = 99;

/// Includes repeated entries from the upstream converter version list.
pub const CONVERTER_MAJORS: &[i32] = &[
    99, 100, 101, 102, 105, 106, 107, 108, 109, 110, 111, 113, 135, 143, 147, 165, 501, 502, 505,
    700, 701, 702, 703, 704, 705, 804, 806, 808, 808, 813, 816, 820, 1022, 1125, 1344, 1446, 1450,
    1451, 1451, 1451, 1451, 1451, 1451, 1451, 1451, 1451, 1456, 1458, 1460, 1466, 1470, 1474, 1475,
    1480, 1481, 1483, 1484, 1486, 1487, 1488, 1490, 1492, 1494, 1496, 1500, 1501, 1502, 1506, 1510,
    1514, 1515, 1624, 1800, 1801, 1802, 1803, 1904, 1905, 1906, 1909, 1911, 1914, 1917, 1918, 1920,
    1925, 1928, 1929, 1931, 1936, 1946, 1948, 1953, 1955, 1961, 1963, 2100, 2202, 2209, 2211, 2218,
    2501, 2502, 2503, 2505, 2508, 2509, 2511, 2514, 2516, 2518, 2519, 2522, 2523, 2527, 2528, 2529,
    2531, 2533, 2535, 2537, 2538, 2550, 2551, 2552, 2553, 2556, 2558, 2568, 2671, 2679, 2680, 2684,
    2686, 2688, 2690, 2691, 2693, 2696, 2700, 2701, 2702, 2704, 2707, 2710, 2717, 2825, 2831, 2832,
    2833, 2838, 2841, 2842, 2843, 2846, 2852, 2967, 2970, 3077, 3078, 3081, 3082, 3083, 3084, 3086,
    3087, 3088, 3090, 3093, 3094, 3097, 3108, 3201, 3203, 3204, 3209, 3214, 3319, 3322, 3438, 3439,
    3440, 3441, 3447, 3448, 3450, 3451, 3459, 3564, 3565, 3566, 3568, 3683, 3685, 3692, 3800, 3803,
    3807, 3808, 3809, 3812, 3813, 3814, 3818, 3820, 3825, 3828, 3833, 3939, 3943, 3945, 4054, 4055,
    4059, 4061, 4064, 4067, 4068, 4081, 4173, 4175, 4176, 4180, 4181, 4185, 4187, 4290, 4291, 4292,
    4293, 4294, 4295, 4296, 4297, 4299, 4300, 4301, 4302, 4303, 4305, 4306, 4307, 4309, 4311, 4312,
    4314, 4420, 4424, 4439, 4535, 4537, 4541, 4544, 4548, 4649, 4651, 4657, 4658, 4661, 4763, 4769,
    4882, 4885, 4888, 4892, 4996, 4997, 5002, 5006, 5007, 5008, 5009, 5012, 5013, 5014, 5016,
];

pub const SUBVERSIONS: &[(i32, i32)] = &[
    (V16W38A + 1, 1),
    (V17W47A, 1),
    (V17W47A, 2),
    (V17W47A, 3),
    (V17W47A, 4),
    (V17W47A, 5),
    (V17W47A, 6),
    (V17W47A, 7),
    (V24W04A + 1, 1),
    (V24W04A + 2, 1),
    (V24W04A + 2, 2),
    (V24W07A + 1, 1),
    (V24W07A + 1, 2),
    (V24W07A + 1, 4),
    (V24W07A + 1, 5),
    (V24W07A + 1, 6),
    (4290, 1),
    (V26_2 + 93, 1),
];

pub const BREAKPOINTS: &[EncodedVersion] = &[
    encode_version(V17W47A, 0),
    encode_version(V17W47A, i32::MAX) + 1,
    encode_version(V1_17_1, i32::MAX) + 1,
    encode_version(V1_18_2, i32::MAX) + 1,
    encode_version(V1_19_4, i32::MAX) + 1,
    encode_version(V24W07A + 1, 5),
    encode_version(V24W07A + 1, i32::MAX) + 1,
    encode_version(V1_20_6, i32::MAX) + 1,
    encode_version(4290, 0) + 1,
    encode_version(V1_21_11, i32::MAX) + 1,
    encode_version(V26_1_2, i32::MAX) + 1,
    encode_version(V26_2, i32::MAX) + 1,
];

static NAMES: LazyLock<BTreeMap<i32, String>> = LazyLock::new(|| {
    let mut names: BTreeMap<_, _> = NAMED
        .iter()
        .map(|&(version, name)| {
            (
                version,
                name[1..]
                    .replace("_PRE", "-PRE")
                    .replace("_RC", "-RC")
                    .replace("_SNAPSHOT", "-SNAPSHOT")
                    .replace('_', ".")
                    .to_ascii_lowercase(),
            )
        })
        .collect();
    for &version in CONVERTER_MAJORS {
        if !names.contains_key(&version) {
            let next = names.range((version + 1)..).next();
            let name = next.map_or_else(
                || format!("unregistered_v{version}"),
                |(&higher, name)| format!("{name}-dev{}", higher - version),
            );
            names.insert(version, name);
        }
    }
    names.insert(MIN_VERSION, "pre_converter".into());
    names
});

pub struct MCVersionRegistry;

impl MCVersionRegistry {
    pub const MAX_IMPLEMENTED_VERSION: i32 = CURRENT_VERSION;

    pub fn max_version() -> i32 {
        Self::versions().next_back().unwrap_or(MIN_VERSION)
    }

    pub fn is_registered_version(version: i32) -> bool {
        NAMES.contains_key(&version)
    }

    pub fn name(version: i32) -> Option<&'static str> {
        NAMES.get(&version).map(String::as_str)
    }

    pub fn versions() -> impl DoubleEndedIterator<Item = i32> {
        NAMES.keys().copied()
    }

    pub fn data_versions() -> impl Iterator<Item = EncodedVersion> {
        Self::versions().flat_map(|major| {
            std::iter::once(encode_version(major, 0)).chain(
                SUBVERSIONS
                    .iter()
                    .filter(move |&&(version, _)| version == major)
                    .map(|&(version, step)| encode_version(version, step)),
            )
        })
    }

    pub fn has_data_converters(major: i32) -> bool {
        CONVERTER_MAJORS.binary_search(&major).is_ok()
    }

    pub fn has_converter_step(version: EncodedVersion) -> bool {
        let major = major_version(version);
        let step = i32::from(version_step(version));
        Self::has_data_converters(major) && (step == 0 || SUBVERSIONS.contains(&(major, step)))
    }
}
