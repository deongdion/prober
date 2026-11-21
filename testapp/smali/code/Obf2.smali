# Two constants made with one name: their fields keep their names.
.class public final enum Lt/smali/Obf2;
.super Ljava/lang/Enum;

.field public static final enum za:Lt/smali/Obf2;
.field public static final enum zb:Lt/smali/Obf2;
.field private static final synthetic zc:[Lt/smali/Obf2;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Obf2;
    const-string v1, "RED"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Obf2;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Obf2;->za:Lt/smali/Obf2;
    new-instance v1, Lt/smali/Obf2;
    const-string v2, "RED"
    const/4 v3, 1
    invoke-direct {v1, v2, v3}, Lt/smali/Obf2;-><init>(Ljava/lang/String;I)V
    sput-object v1, Lt/smali/Obf2;->zb:Lt/smali/Obf2;
    filled-new-array {v0, v1}, [Lt/smali/Obf2;
    move-result-object v0
    sput-object v0, Lt/smali/Obf2;->zc:[Lt/smali/Obf2;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Obf2;
    .registers 1
    sget-object v0, Lt/smali/Obf2;->zc:[Lt/smali/Obf2;
    invoke-virtual {v0}, [Lt/smali/Obf2;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Obf2;
    return-object v0
.end method

.method static first()Lt/smali/Obf2;
    .registers 1
    sget-object v0, Lt/smali/Obf2;->za:Lt/smali/Obf2;
    return-object v0
.end method
