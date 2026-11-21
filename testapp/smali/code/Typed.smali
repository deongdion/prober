# An enum method reading another class's field of a body's class: left as it is.
.class public abstract enum Lt/smali/Typed;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Typed;
.field public static final enum TWO:Lt/smali/Typed;
.field private static final synthetic $VALUES:[Lt/smali/Typed;

.method static constructor <clinit>()V
    .registers 4
    new-instance v0, Lt/smali/Typed$1;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Typed$1;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Typed;->ONE:Lt/smali/Typed;
    new-instance v0, Lt/smali/Typed;
    const-string v1, "TWO"
    const/4 v2, 1
    invoke-direct {v0, v1, v2}, Lt/smali/Typed;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Typed;->TWO:Lt/smali/Typed;
    sget-object v1, Lt/smali/Typed;->ONE:Lt/smali/Typed;
    filled-new-array {v1, v0}, [Lt/smali/Typed;
    move-result-object v0
    sput-object v0, Lt/smali/Typed;->$VALUES:[Lt/smali/Typed;
    return-void
.end method

.method private constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method synthetic constructor <init>(Ljava/lang/String;ILt/smali/Typed$1;)V
    .registers 4
    invoke-direct {p0, p1, p2}, Lt/smali/Typed;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Typed;
    .registers 1
    sget-object v0, Lt/smali/Typed;->$VALUES:[Lt/smali/Typed;
    invoke-virtual {v0}, [Lt/smali/Typed;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Typed;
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

.method static peek()Ljava/lang/Object;
    .registers 1
    sget-object v0, Lt/smali/TypedHolder;->f:Lt/smali/Typed$1;
    return-object v0
.end method
