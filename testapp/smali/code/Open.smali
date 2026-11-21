# A constructor a shrinker made public: written without `public`.
.class public final enum Lt/smali/Open;
.super Ljava/lang/Enum;

.field public static final enum ONE:Lt/smali/Open;
.field private static final synthetic $VALUES:[Lt/smali/Open;
.field public static LAST:Ljava/lang/Object;

.method static constructor <clinit>()V
    .registers 3
    new-instance v0, Lt/smali/Open;
    const-string v1, "ONE"
    const/4 v2, 0
    invoke-direct {v0, v1, v2}, Lt/smali/Open;-><init>(Ljava/lang/String;I)V
    sput-object v0, Lt/smali/Open;->ONE:Lt/smali/Open;
    filled-new-array {v0}, [Lt/smali/Open;
    move-result-object v0
    sput-object v0, Lt/smali/Open;->$VALUES:[Lt/smali/Open;

    return-void
.end method

.method public constructor <init>(Ljava/lang/String;I)V
    .registers 3
    invoke-direct {p0, p1, p2}, Ljava/lang/Enum;-><init>(Ljava/lang/String;I)V
    return-void
.end method

.method public static values()[Lt/smali/Open;
    .registers 1
    sget-object v0, Lt/smali/Open;->$VALUES:[Lt/smali/Open;
    invoke-virtual {v0}, [Lt/smali/Open;->clone()Ljava/lang/Object;
    move-result-object v0
    check-cast v0, [Lt/smali/Open;
    return-object v0
.end method
