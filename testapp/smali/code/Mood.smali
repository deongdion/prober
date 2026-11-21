# An enum whose constant has a body: its class reached through a synthetic constructor taking a null; the body calls a static method of the enum through its own class.
.class public abstract enum Lt/smali/Mood;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Mood;
.field public static final enum TWO:Lt/smali/Mood;
.field private static final synthetic $VALUES:[Lt/smali/Mood;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Mood$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Mood$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Mood;->ONE:Lt/smali/Mood;
    new-instance v0, Lt/smali/Mood;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Mood;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Mood;->TWO:Lt/smali/Mood;
    sget-object v1, Lt/smali/Mood;->ONE:Lt/smali/Mood;
    filled-new-array {v1, v0}, [Lt/smali/Mood;
    move-result-object v0
    sput-object v0, Lt/smali/Mood;->$VALUES:[Lt/smali/Mood;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Mood$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Mood;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Mood;
    .registers 1
    sget-object v0, Lt/smali/Mood;->$VALUES:[Lt/smali/Mood;
    invoke-virtual {v0}, [Lt/smali/Mood;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Mood;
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
