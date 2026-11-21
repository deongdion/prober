# An enum method naming a body's class: left as it is.
.class public abstract enum Lt/smali/Named;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Named;
.field public static final enum TWO:Lt/smali/Named;
.field private static final synthetic $VALUES:[Lt/smali/Named;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Named$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Named$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Named;->ONE:Lt/smali/Named;
    new-instance v0, Lt/smali/Named;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Named;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Named;->TWO:Lt/smali/Named;
    sget-object v1, Lt/smali/Named;->ONE:Lt/smali/Named;
    filled-new-array {v1, v0}, [Lt/smali/Named;
    move-result-object v0
    sput-object v0, Lt/smali/Named;->$VALUES:[Lt/smali/Named;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Named$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Named;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Named;
    .registers 1
    sget-object v0, Lt/smali/Named;->$VALUES:[Lt/smali/Named;
    invoke-virtual {v0}, [Lt/smali/Named;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Named;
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

.method static check(Ljava/lang/Object;)Z
    .registers 2
    instance-of v0, p0, Lt/smali/Named$1;
    return v0
.end method
