localparam [5:0] FADD=0, FSUB=1, FMUL=2, FMA=3, VADD=4, VSUB=5, VMUL=6,
                 VMIN=7, VMAX=8, VABS=9, VCMP=10, VSEL=11, VBCAST=12, VEXT=13,
                 VRED_ADD=14, VRED_MAX=15, VFMA=16, VCVT=17, VDOT_B=18, VDOT8=19, VRCP=20, VRSQ=21, VEXP2=22,
                 VAND=23, VOR=24, VXOR=25, VSHL=26, VSHR=27, VSRA=28,
                 VPERM=29, VFIND=30, VCMPEQB=31;

function automatic `STRATA_F_FN(is_integer_lane)(input [3:0] type_code);
    `STRATA_F_FN(is_integer_lane)=(type_code>=3 && type_code<=5) || (type_code>=7 && type_code<=9);
endfunction

function automatic [1:0] `STRATA_F_FN(lane_width_selector)(input [3:0] type_code);
    case(type_code)
        5,9:`STRATA_F_FN(lane_width_selector)=0;
        4,8:`STRATA_F_FN(lane_width_selector)=1;
        default:`STRATA_F_FN(lane_width_selector)=2;
    endcase
endfunction

function automatic `STRATA_F_FN(cmp_condition)(input [3:0] condition_code, input equal, signed_lt, unsigned_lt);
    case(condition_code)
        0:`STRATA_F_FN(cmp_condition)=equal;
        1:`STRATA_F_FN(cmp_condition)=!equal;
        2:`STRATA_F_FN(cmp_condition)=signed_lt;
        3:`STRATA_F_FN(cmp_condition)=signed_lt || equal;
        4:`STRATA_F_FN(cmp_condition)=!(signed_lt || equal);
        5:`STRATA_F_FN(cmp_condition)=!signed_lt;
        6:`STRATA_F_FN(cmp_condition)=unsigned_lt;
        7:`STRATA_F_FN(cmp_condition)=unsigned_lt || equal;
        8:`STRATA_F_FN(cmp_condition)=!(unsigned_lt || equal);
        9:`STRATA_F_FN(cmp_condition)=!unsigned_lt;
        default:`STRATA_F_FN(cmp_condition)=0;
    endcase
endfunction
