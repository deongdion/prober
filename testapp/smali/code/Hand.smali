# A body's class named by another class's method type: left as it is.
.class public abstract enum Lt/smali/Hand;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Hand;
.field public static final enum TWO:Lt/smali/Hand;
.field private static final synthetic $VALUES:[Lt/smali/Hand;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Hand$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Hand$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Hand;->ONE:Lt/smali/Hand;
    new-instance v0, Lt/smali/Hand;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Hand;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Hand;->TWO:Lt/smali/Hand;
    sget-object v1, Lt/smali/Hand;->ONE:Lt/smali/Hand;
    filled-new-array {v1, v0}, [Lt/smali/Hand;
    move-result-object v0
    sput-object v0, Lt/smali/Hand;->$VALUES:[Lt/smali/Hand;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Hand$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Hand;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Hand;
    .registers 1
    sget-object v0, Lt/smali/Hand;->$VALUES:[Lt/smali/Hand;
    invoke-virtual {v0}, [Lt/smali/Hand;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Hand;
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
