# A register a constant with a body was made in, then a plain one, read after the
# constants: left as it is (a register a body's constant is made in is not read as a
# constant at all).
.class public abstract enum Lt/smali/Mood3;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Mood3;
.field public static final enum TWO:Lt/smali/Mood3;
.field public static LAST:Ljava/lang/Object;
.field private static final synthetic $VALUES:[Lt/smali/Mood3;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Mood3$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Mood3$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Mood3;->ONE:Lt/smali/Mood3;
    new-instance v0, Lt/smali/Mood3;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Mood3;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Mood3;->TWO:Lt/smali/Mood3;
    sget-object v1, Lt/smali/Mood3;->ONE:Lt/smali/Mood3;
    filled-new-array {v1, v0}, [Lt/smali/Mood3;
    move-result-object v1
    sput-object v1, Lt/smali/Mood3;->$VALUES:[Lt/smali/Mood3;
    sput-object v0, Lt/smali/Mood3;->LAST:Ljava/lang/Object;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Mood3$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Mood3;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Mood3;
    .registers 1
    sget-object v0, Lt/smali/Mood3;->$VALUES:[Lt/smali/Mood3;
    invoke-virtual {v0}, [Lt/smali/Mood3;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Mood3;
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
