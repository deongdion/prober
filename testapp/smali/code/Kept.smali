# An enum field of a body's class: left as it is.
.class public abstract enum Lt/smali/Kept;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Kept;
.field public static final enum TWO:Lt/smali/Kept;
.field private static final synthetic $VALUES:[Lt/smali/Kept;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Kept$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Kept$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Kept;->ONE:Lt/smali/Kept;
    new-instance v0, Lt/smali/Kept;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Kept;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Kept;->TWO:Lt/smali/Kept;
    sget-object v1, Lt/smali/Kept;->ONE:Lt/smali/Kept;
    filled-new-array {v1, v0}, [Lt/smali/Kept;
    move-result-object v0
    sput-object v0, Lt/smali/Kept;->$VALUES:[Lt/smali/Kept;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Kept$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Kept;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Kept;
    .registers 1
    sget-object v0, Lt/smali/Kept;->$VALUES:[Lt/smali/Kept;
    invoke-virtual {v0}, [Lt/smali/Kept;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Kept;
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

.field static last:Lt/smali/Kept$1;
