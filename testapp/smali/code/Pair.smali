# Two constants with bodies, both through the first body's marker class.
.class public abstract enum Lt/smali/Pair;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Pair;
.field public static final enum TWO:Lt/smali/Pair;
.field private static final synthetic $VALUES:[Lt/smali/Pair;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Pair$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Pair$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Pair;->ONE:Lt/smali/Pair;
    new-instance v0, Lt/smali/Pair$2;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Pair$2;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Pair;->TWO:Lt/smali/Pair;
    sget-object v1, Lt/smali/Pair;->ONE:Lt/smali/Pair;
    filled-new-array {v1, v0}, [Lt/smali/Pair;
    move-result-object v0
    sput-object v0, Lt/smali/Pair;->$VALUES:[Lt/smali/Pair;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Pair$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Pair;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Pair;
    .registers 1
    sget-object v0, Lt/smali/Pair;->$VALUES:[Lt/smali/Pair;
    invoke-virtual {v0}, [Lt/smali/Pair;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Pair;
    return-object v0
.end method

.method static helper()Ljava/lang/String;
    .registers 1
    const-string v0, "h"
    return-object v0
.end method

.method public describe()Ljava/lang/String;
    .registers 2
    const-string v0, "plain"
    return-object v0
.end method
